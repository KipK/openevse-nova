//! Session limits by a value of the car under random messages, plugs, commands, restarts and stores
//! (change `m3-vehicle-data`, task 1.4): I1, I2, I3, I4, I9. Three oracles:
//! - `charger_support::vehicle` works "reached" out again from the messages, the plug-ins, the stores
//!   and the commands, and `charger_support::limit` compares it with the charger after every call;
//! - a twin that hears nothing of the car and never gets such a limit: until the first one is
//!   reached, both send the same frames and decide the same;
//! - while one is reached: a pause is asked, nothing wakes the controller, and no cap that the drawn
//!   current leaves alone is above the twin's.
//!
//! L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::config;
use charger_support::crash::Blind;
use charger_support::flash::{LIMIT_AGE_MS, METER_AGE_MS};
use charger_support::house::{controller, option_on, House, Sun};
use charger_support::vehicle::is_by_the_car;
use evse_core::charger::{ChargerConfig, Command, LimitValue, Mode, Rejected};
use evse_core::constraints::{CapSource, CapState, ControllerTarget, Gate};
use evse_core::measurement::{Quantity, RangeUnit};
use evse_core::shedding::Settings as Shedding;
use proptest::prelude::*;
use proptest::sample::select;
use proptest::test_runner::{TestError, TestRunner};
use std::cell::RefCell;

const SOC: Quantity = Quantity::VehicleSoc;
const RANGE: Quantity = Quantity::VehicleRange;
const DAY_AND_A_SECOND_MS: u64 = 86_401_000;

/// Which run of Nova comes to an end.
#[derive(Clone, Copy, Debug)]
enum End {
    /// Nova alone, its hand-over note kept: a crash or a planned restart.
    Restart,
    /// Nova alone loses its power, and the note.
    NovaOff,
    /// The controller too.
    PowerCut,
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Run(u64),
    /// A live message.
    Tells(Quantity, &'static str),
    /// The last message of a topic again, live.
    TellsAgain(Quantity),
    /// A retained message that is not the last one.
    Replays(Quantity, &'static str),
    /// The MQTT session is lost for this long, the meter silent; then the broker replays the last
    /// message of each topic.
    SessionLost(u64),
    /// A limit by state of charge, or by range in the unit of the topics or in the other one.
    SocLimit(u32),
    RangeLimit {
        target: u32,
        other_unit: bool,
    },
    /// The limit in force once more, that much lower.
    LimitAgain(u32),
    Cmd(Command),
    Press,
    Plug(bool),
    Sun(Sun),
    StoreVehicle(RangeUnit),
    /// The car leaves and comes back, a limit is set, and the last message is told again, live.
    ComesBack(Quantity),
    /// The installer changes the unit under a limit, and the car tells its range in it.
    OtherUnit(&'static str),
    StoreMqtt,
    /// The line to the controller is cut for this long.
    Cut(u64),
    Reboot,
    /// The clock jumps past the longest age of a value.
    DayLater,
    Away {
        end: End,
        ms: u64,
        /// A vehicle there from then on, or none.
        plug: Option<bool>,
        /// How old the stored copies are.
        meter_age_ms: u64,
        limit_age_ms: u64,
    },
}

fn quantity() -> impl Strategy<Value = Quantity> {
    prop_oneof![
        5 => Just(SOC),
        5 => Just(RANGE),
        1 => Just(Quantity::VehicleChargeTimeLeft),
        1 => Just(Quantity::VehicleChargeLimit),
    ]
}

/// Few values, around the targets: repeats, returns below a target and retained values above it are
/// common.
fn payload(quantity: Quantity) -> impl Strategy<Value = &'static str> {
    let numbers: &'static [&'static str] = match quantity {
        Quantity::VehicleSoc => &["0", "40", "62", "79.9", "80", "90", "100"],
        Quantity::VehicleRange => &["0", "150", "299.9", "300", "400", "2000"],
        _ => &["0", "50", "3600"],
    };
    let bad: &'static [&'static str] = &["unavailable", "", "-1", "2000.001", "604800.5", "1e2"];
    prop_oneof![12 => select(numbers.to_vec()), 1 => select(bad.to_vec())]
}

fn message() -> impl Strategy<Value = (Quantity, &'static str)> {
    quantity().prop_flat_map(|q| (Just(q), payload(q)))
}

fn unit() -> impl Strategy<Value = RangeUnit> {
    prop_oneof![Just(RangeUnit::Km), Just(RangeUnit::Mi)]
}

fn sun() -> impl Strategy<Value = Sun> {
    prop_oneof![3 => Just(Sun::Spare(25_000)), 1 => Just(Sun::Spare(-300)), 1 => Just(Sun::Bad)]
}

fn command() -> impl Strategy<Value = Command> {
    prop_oneof![
        5 => Just(Command::Resume),
        2 => Just(Command::Pause),
        3 => Just(Command::Boost { duration_s: Some(900) }),
        2 => Just(Command::SetMode(Mode::Off)),
        4 => Just(Command::SetMode(Mode::Normal)),
        3 => Just(Command::SetMode(Mode::Solar)),
        2 => (1_000u32..3_000).prop_map(|wh| Command::SetSessionLimit(LimitValue::EnergyWh(wh))),
        1 => (300u32..900).prop_map(|s| Command::SetSessionLimit(LimitValue::DurationS(s))),
        1 => Just(Command::ClearSessionLimit),
        1 => (6_000u32..32_000).prop_map(|limit_ma| Command::SetPermanentLimit { limit_ma }),
    ]
}

fn away() -> impl Strategy<Value = Op> {
    (
        prop_oneof![Just(End::Restart), Just(End::NovaOff), Just(End::PowerCut)],
        1u64..100_000,
        prop_oneof![2 => Just(None), 2 => Just(Some(false)), 1 => Just(Some(true))],
        prop_oneof![1 => Just(0), 2 => 0..=METER_AGE_MS],
        prop_oneof![1 => Just(0), 2 => 0..=LIMIT_AGE_MS],
    )
        .prop_map(|(end, ms, plug, meter_age_ms, limit_age_ms)| Op::Away {
            end,
            ms,
            plug,
            meter_age_ms,
            limit_age_ms,
        })
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        10 => (1u64..120_000).prop_map(Op::Run),
        20 => message().prop_map(|(q, payload)| Op::Tells(q, payload)),
        4 => quantity().prop_map(Op::TellsAgain),
        4 => message().prop_map(|(q, payload)| Op::Replays(q, payload)),
        5 => (1u64..60_000).prop_map(Op::SessionLost),
        10 => select(vec![50u32, 80, 90]).prop_map(Op::SocLimit),
        10 => (select(vec![200u32, 300, 350]), prop::bool::weighted(0.1))
            .prop_map(|(target, other_unit)| Op::RangeLimit { target, other_unit }),
        5 => select(vec![0u32, 0, 10]).prop_map(Op::LimitAgain),
        10 => command().prop_map(Op::Cmd),
        1 => Just(Op::Press),
        5 => prop_oneof![1 => Just(false), 2 => Just(true)].prop_map(Op::Plug),
        2 => sun().prop_map(Op::Sun),
        2 => unit().prop_map(Op::StoreVehicle),
        2 => prop_oneof![Just(SOC), Just(RANGE)].prop_map(Op::ComesBack),
        3 => payload(RANGE).prop_map(Op::OtherUnit),
        1 => Just(Op::StoreMqtt),
        1 => (1_000u64..60_000).prop_map(Op::Cut),
        1 => Just(Op::Reboot),
        1 => Just(Op::DayLater),
        4 => away(),
    ]
}

/// What the cases met.
#[derive(Debug, Default)]
struct Met {
    /// Limits reached by state of charge, by range in km, in miles.
    reached: [u32; 3],
    /// A live message at the target or beyond that only repeats what was known.
    repeats_ignored: u32,
    /// A retained one.
    retained_ignored: u32,
    /// A reached limit asked again, and with its value gone or below the target.
    asked_again: u32,
    asked_again_without_the_value: u32,
    /// Reached at once by a command, from a live value kept through a replay.
    kept_through_a_reconnection: u32,
    /// Ended by the first known absence after a start.
    ended_after_a_restart: u32,
    /// The unit changed under a limit, and a message at its target in the other unit.
    unit_changed: u32,
    other_unit_ignored: u32,
    too_old: u32,
}

struct Pair {
    with: House,
    /// The same without the values of the car.
    twin: House,
    /// Frames of both already compared.
    compared: usize,
    /// A limit by the car was reached: from there the two go apart.
    apart: bool,
    /// The one of `with` that is reached, at the last look.
    reached: Option<LimitValue>,
    /// Nova restarted with a limit by the car, and does not know yet whether one is there.
    waits_for_presence: bool,
}

fn by_the_car(house: &House) -> Option<(LimitValue, bool)> {
    let limit = house.h.ch.session_limit()?.limit;
    is_by_the_car(limit.value).then_some((limit.value, limit.reached))
}

fn reached_by_the_car(house: &House) -> Option<LimitValue> {
    by_the_car(house)
        .filter(|(_, reached)| *reached)
        .map(|l| l.0)
}

fn presence(house: &House) -> Option<bool> {
    house.h.ch.state(house.h.now).energy.presence
}

/// The topic and the target, in thousandths.
fn waits_for(limit: LimitValue) -> (Quantity, i32) {
    match limit {
        LimitValue::SocPct(target) => (SOC, target as i32 * 1_000),
        LimitValue::RangeKm(target) | LimitValue::RangeMi(target) => (RANGE, target as i32 * 1_000),
        LimitValue::DurationS(_) | LimitValue::EnergyWh(_) => panic!("counts"),
    }
}

/// Whether the installer's unit is the one of the limit.
fn reads(house: &House, limit: LimitValue) -> bool {
    match limit {
        LimitValue::RangeKm(_) => house.h.vehicle.unit() == RangeUnit::Km,
        LimitValue::RangeMi(_) => house.h.vehicle.unit() == RangeUnit::Mi,
        _ => true,
    }
}

fn house(mode: Mode, power_limit_w: Option<u32>, unit: RangeUnit) -> House {
    let mut ctl = controller();
    ctl.ev_flag = true;
    let cfg = ChargerConfig {
        installer_phases: 3,
        ..config()
    };
    let mut house = House::with(cfg, option_on(), mode, Sun::Spare(25_000), ctl);
    if let Some(power_limit_w) = power_limit_w {
        *house.shedding() = Shedding {
            enabled: true,
            power_limit_w,
            rise_filter_s: 0,
            ..Shedding::DISABLED
        };
    }
    house.h.vehicle.store(unit);
    house.start();
    house.run(5_000);
    house
}

type Checked = Result<(), TestCaseError>;

impl Pair {
    fn new(mode: Mode, power_limit_w: Option<u32>, unit: RangeUnit) -> Pair {
        Pair {
            with: house(mode, power_limit_w, unit),
            twin: house(mode, power_limit_w, unit),
            compared: 0,
            apart: false,
            reached: None,
            waits_for_presence: false,
        }
    }

    fn both(&mut self, mut f: impl FnMut(&mut House)) {
        f(&mut self.with);
        f(&mut self.twin);
    }

    /// Both in turns of 500 ms at most, judged after each.
    fn run(&mut self, ms: u64, met: &mut Met) -> Checked {
        let end = self.with.h.now + ms;
        while self.with.h.now < end {
            let step = (end - self.with.h.now).min(500);
            let (sent, unlocks) = (self.with.h.sent.len(), self.with.h.unlocks.len());
            let before = reached_by_the_car(&self.with);
            self.both(|house| house.run(step));
            if before.is_some() && reached_by_the_car(&self.with) == before {
                // I3: the release of the boot lock wakes nothing.
                let unlocks = &self.with.h.unlocks[unlocks..];
                for (i, frame) in self.with.h.sent.iter().enumerate().skip(sent) {
                    let wakes = frame.body == "FE" || frame.body == "SB" && !unlocks.contains(&i);
                    prop_assert!(!wakes, "{:?} while {:?} is reached", frame, before);
                }
            }
            self.judge(met)?;
        }
        Ok(())
    }

    fn judge(&mut self, met: &mut Met) -> Checked {
        let reached = reached_by_the_car(&self.with);
        if let (None, Some(limit)) = (self.reached, reached) {
            let kind = match limit {
                LimitValue::SocPct(_) => 0,
                LimitValue::RangeKm(_) => 1,
                _ => 2,
            };
            met.reached[kind] += 1;
        }
        self.reached = reached;
        if self.waits_for_presence {
            let ended = by_the_car(&self.with).is_none();
            let there = presence(&self.with);
            // Ended before that: by a command.
            self.waits_for_presence = there.is_none() && !ended;
            met.ended_after_a_restart += u32::from(there == Some(false) && ended);
        }
        self.compare_frames()?;
        if !self.apart {
            self.compare_decisions()?;
        }
        if reached.is_some() {
            self.check_reached()?;
        }
        Ok(())
    }

    /// I1: until the first limit by the car is reached, the same frames at the same times.
    fn compare_frames(&mut self) -> Checked {
        if self.apart {
            return Ok(());
        }
        let first_ms = self.with.h.limit.first_by_the_car_ms;
        self.apart = first_ms.is_some();
        let frames = |house: &House, from: usize| {
            let until_ms = first_ms.unwrap_or(u64::MAX);
            let new = house.h.sent[from..].iter();
            let before = new.take_while(|f| f.at_ms < until_ms);
            before
                .map(|f| (f.at_ms, f.body.clone()))
                .collect::<Vec<_>>()
        };
        let with = frames(&self.with, self.compared);
        prop_assert_eq!(&with, &frames(&self.twin, self.compared));
        self.compared += with.len();
        Ok(())
    }

    fn compare_decisions(&self) -> Checked {
        let decisions = |house: &House| {
            let s = house.h.ch.state(house.h.now);
            (
                (s.status, s.permitted_ma, s.binding, s.closed, s.requested),
                (s.resume_at_ms, s.shedding, house.h.ch.solar_status()),
            )
        };
        prop_assert_eq!(decisions(&self.with), decisions(&self.twin));
        Ok(())
    }

    fn check_reached(&self) -> Checked {
        let state = self.with.h.ch.state(self.with.h.now);
        prop_assert!(state.closed.contains(Gate::SessionLimit));
        prop_assert_eq!(state.requested, ControllerTarget::Pause);
        let twin = self.twin.h.ch.state(self.twin.h.now);
        for (with, twin) in state.caps.iter().zip(&twin.caps) {
            let (Some(with_ma), Some(twin_ma)) = (with.state.value_ma(), twin.state.value_ma())
            else {
                // Read from the controller, not yet or not any more; Nova's own are always there.
                prop_assert!(!matches!(
                    with.source,
                    CapSource::Installer | CapSource::User
                ));
                continue;
            };
            // Too old after a jump of the clock, so held at the least until the controller is asked
            // again; the two ask at other times, once one of them sleeps.
            if matches!(twin.state, CapState::Stale { .. }) {
                continue;
            }
            let follows_the_draw = matches!(
                with.source,
                CapSource::CommsLoss | CapSource::LoadShedding | CapSource::Solar
            );
            prop_assert!(
                follows_the_draw || with_ma <= twin_ma,
                "{:?}: {} above {}",
                with.source,
                with_ma,
                twin_ma
            );
        }
        Ok(())
    }

    /// A message for `with`, and the same time for its twin.
    fn message(&mut self, quantity: Quantity, payload: &str, retained: bool, met: &mut Met) {
        if retained {
            self.with.broker_replays(quantity, payload);
        } else {
            self.with.car_tells(quantity, payload);
        }
        self.twin.run(1);
        self.twin.run(1);
        let told = self.with.h.vehicle.latest(quantity).expect("just told");
        let Some((limit, false)) = by_the_car(&self.with) else {
            return;
        };
        let (needed, target) = waits_for(limit);
        let there = presence(&self.with) == Some(true);
        if !there || quantity != needed || told.number().is_none_or(|value| value < target) {
            return;
        }
        // At the target, and the charge goes on.
        if !reads(&self.with, limit) {
            met.other_unit_ignored += 1;
        } else if retained {
            met.retained_ignored += 1;
        } else {
            met.repeats_ignored += 1;
        }
    }

    fn store_vehicle(&mut self, unit: RangeUnit, met: &mut Met) {
        let limit = by_the_car(&self.with);
        self.with.store_vehicle(unit);
        self.twin.run(1);
        let other = limit.is_some_and(|(limit, _)| !reads(&self.with, limit));
        met.unit_changed += u32::from(other);
    }

    fn command(&mut self, cmd: Command) -> Checked {
        let with = self.with.h.command(cmd).map(|_| ());
        let twin = self.twin.h.command(cmd).map(|_| ());
        if self.with.h.limit.first_by_the_car_ms.is_none() {
            prop_assert_eq!(with, twin, "{:?}", cmd);
        }
        Ok(())
    }

    fn car_limit(&mut self, value: LimitValue, met: &mut Met) -> Checked {
        let before = by_the_car(&self.with);
        let answer = self.with.h.command(Command::SetSessionLimit(value));
        let after = by_the_car(&self.with);
        let latest = self.with.h.vehicle.latest(waits_for(value).0);
        let latest_milli = latest.and_then(|m| m.number());
        if answer.is_err() {
            prop_assert_eq!(answer, Err(Rejected::VehicleValueUnavailable));
            prop_assert_eq!(after, before, "refused");
            met.too_old += u32::from(reads(&self.with, value) && latest_milli.is_some());
            return Ok(());
        }
        let Some((kept, reached)) = after else {
            // The frames of this call showed that the vehicle left: the limit ended at once.
            prop_assert_eq!(presence(&self.with), Some(false), "accepted");
            self.twin.command(Command::ClearSessionLimit);
            return Ok(());
        };
        if after == before && before.is_some_and(|(_, reached)| reached) {
            // I4.
            met.asked_again += 1;
            let there = latest_milli.is_some_and(|v| v >= waits_for(value).1);
            met.asked_again_without_the_value += u32::from(!there);
            return Ok(());
        }
        prop_assert_eq!(kept, value);
        // For the twin the limit in force ends, and no other begins.
        self.twin.command(Command::ClearSessionLimit);
        let replayed = latest.is_some_and(|m| m.retained);
        met.kept_through_a_reconnection += u32::from(reached && replayed);
        Ok(())
    }

    fn go_away(&mut self, end: End, ms: u64, plug: Option<bool>, (meter, limit): (u64, u64)) {
        self.waits_for_presence = by_the_car(&self.with).is_some();
        self.both(|house| {
            let now = house.h.now;
            if let Some(there) = plug {
                house.h.ctl.awake_state = if there { 0x03 } else { 0x01 };
                if matches!(house.h.ctl.state, 0x01..=0x03) {
                    let _lost = house.h.ctl.wake_by_itself(now);
                }
            }
            let settings = house.h.ch.settings();
            match end {
                End::PowerCut => house.power_cut(ms, meter, limit),
                End::Restart => {
                    house.h.stored = house.h.flash.stored(now, meter, limit);
                    house.h.crash_nova_blind(ms, Blind::Nothing, 0, false);
                }
                End::NovaOff => {
                    house.h.stored = house.h.flash.stored(now, meter, limit);
                    house.h.jump(ms);
                    house.h.restart_nova(settings);
                }
            }
        });
    }

    fn apply(&mut self, op: Op, met: &mut Met) -> Checked {
        match op {
            Op::Run(ms) => self.run(ms, met)?,
            Op::Tells(quantity, payload) => self.message(quantity, payload, false, met),
            Op::TellsAgain(quantity) => {
                if let Some(value) = self.latest(quantity) {
                    self.message(quantity, &value, false, met);
                }
            }
            Op::Replays(quantity, payload) => self.message(quantity, payload, true, met),
            Op::SessionLost(ms) => {
                let sun = self.with.sun;
                self.both(|house| house.sun = Sun::Silent);
                self.run(ms, met)?;
                self.both(|house| house.sun = sun);
                for quantity in Quantity::VEHICLE {
                    if let Some(value) = self.latest(quantity) {
                        self.message(quantity, &value, true, met);
                    }
                }
            }
            Op::SocLimit(target) => self.car_limit(LimitValue::SocPct(target), met)?,
            Op::RangeLimit { target, other_unit } => {
                let km = (self.with.h.vehicle.unit() == RangeUnit::Km) != other_unit;
                let limit = if km {
                    LimitValue::RangeKm
                } else {
                    LimitValue::RangeMi
                };
                self.car_limit(limit(target), met)?;
            }
            Op::LimitAgain(lower) => {
                if let Some((limit, _)) = by_the_car(&self.with) {
                    // The least range, so never refused for its bounds.
                    let less = |target: u32| target.saturating_sub(lower).max(10);
                    let value = match limit {
                        LimitValue::SocPct(target) => LimitValue::SocPct(less(target)),
                        LimitValue::RangeKm(target) => LimitValue::RangeKm(less(target)),
                        LimitValue::RangeMi(target) => LimitValue::RangeMi(less(target)),
                        counts => counts,
                    };
                    self.car_limit(value, met)?;
                }
            }
            Op::Cmd(cmd) => self.command(cmd)?,
            Op::Press => self.both(House::press),
            Op::Plug(there) => self.both(|house| house.plug(there)),
            Op::Sun(sun) => self.both(|house| house.sun(sun)),
            Op::StoreVehicle(unit) => self.store_vehicle(unit, met),
            Op::ComesBack(quantity) => {
                for there in [false, true] {
                    self.both(|house| house.plug(there));
                    self.run(5_000, met)?;
                }
                let target = match (quantity, self.with.h.vehicle.unit()) {
                    (SOC, _) => LimitValue::SocPct(50),
                    (_, RangeUnit::Km) => LimitValue::RangeKm(200),
                    (_, RangeUnit::Mi) => LimitValue::RangeMi(200),
                };
                self.car_limit(target, met)?;
                if let Some(value) = self.latest(quantity) {
                    self.message(quantity, &value, false, met);
                }
            }
            Op::OtherUnit(payload) => {
                let unit = match self.with.h.vehicle.unit() {
                    RangeUnit::Km => RangeUnit::Mi,
                    RangeUnit::Mi => RangeUnit::Km,
                };
                self.store_vehicle(unit, met);
                self.message(RANGE, payload, false, met);
            }
            Op::StoreMqtt => self.both(House::store_mqtt),
            Op::Cut(ms) => {
                self.both(|house| house.h.ctl.mute = true);
                self.run(ms, met)?;
                self.both(|house| house.h.ctl.mute = false);
            }
            // Not `House::reboot`: the resync may release the boot lock at once.
            Op::Reboot => self.both(|house| {
                let at = house.h.ctl.boot(house.h.now, false);
                house.h.inject(&at);
            }),
            Op::DayLater => self.both(|house| house.h.jump(DAY_AND_A_SECOND_MS)),
            Op::Away {
                end,
                ms,
                plug,
                meter_age_ms,
                limit_age_ms,
            } => self.go_away(end, ms, plug, (meter_age_ms, limit_age_ms)),
        }
        self.judge(met)?;
        self.run(1, met)
    }

    /// The number of the last message, as a payload; `None` for a bad one or none.
    fn latest(&self, quantity: Quantity) -> Option<String> {
        let milli = self.with.h.vehicle.latest(quantity)?.value.ok()?;
        (milli >= 0).then(|| format!("{}.{:03}", milli / 1_000, milli % 1_000))
    }
}

/// I1 to I4 and I9. Longer by hand: `PROPTEST_CASES=20000`.
#[test]
fn a_value_of_the_car_only_ever_stops_a_charge() {
    let config = ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    };
    let cases = config.cases;
    let mut runner = TestRunner::new(config);
    let start = (
        prop_oneof![3 => Just(Mode::Normal), 2 => Just(Mode::Solar)],
        prop_oneof![2 => Just(None), 1 => (6_000u32..30_000).prop_map(Some)],
        unit(),
        message(),
    );
    let met = RefCell::new(Met::default());
    let ops = proptest::collection::vec(op(), 20..80);
    let result = runner.run(
        &(start, ops),
        |((mode, power_limit_w, unit, first), ops)| {
            let met = &mut *met.borrow_mut();
            let mut pair = Pair::new(mode, power_limit_w, unit);
            for op in core::iter::once(Op::Tells(first.0, first.1)).chain(ops) {
                pair.apply(op, met)?;
                if pair.with.h.crossed_a_reset || pair.twin.h.crossed_a_reset {
                    break;
                }
            }
            Ok(())
        },
    );
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, input)) => panic!("{reason}\n{input:?}"),
        Err(e) => panic!("{e}"),
    }
    let met = met.into_inner();
    eprintln!("{cases} cases: {met:?}");
    // A third of the shares of three runs of the default size.
    for (what, n, min) in [
        ("reached by state of charge", met.reached[0], 0.16),
        ("reached by range in km", met.reached[1], 0.09),
        ("reached by range in miles", met.reached[2], 0.08),
        ("repeats ignored", met.repeats_ignored, 0.08),
        ("retained ignored", met.retained_ignored, 0.05),
        ("asked again", met.asked_again, 0.3),
        (
            "asked again without the value",
            met.asked_again_without_the_value,
            0.13,
        ),
        (
            "kept through a reconnection",
            met.kept_through_a_reconnection,
            0.06,
        ),
        ("ended after a restart", met.ended_after_a_restart, 0.045),
        ("unit changed", met.unit_changed, 0.11),
        ("other unit ignored", met.other_unit_ignored, 0.025),
        ("too old", met.too_old, 0.06),
    ] {
        assert!(
            f64::from(n) > min * f64::from(cases),
            "{what}: {n} of {cases}, {met:?}"
        );
    }
}
