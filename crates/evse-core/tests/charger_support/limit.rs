//! The session limit as it must be (change `m2-session-limits`, group 1): from the accepted
//! commands, the resume decisions, the published counters and what a restart found stored, never
//! from the limit of the core. A limit by a value of the car (change `m3-vehicle-data`) is reached
//! as [`Vehicle`] says, and by nothing else; from then on it stays reached.
use super::flash::Stored;
use super::vehicle::{is_by_the_car, Vehicle};
use evse_core::charger::{Charger, EnergyCounters, LimitValue, Rejected};
use evse_core::constraints::{ControllerTarget, Gate};
use evse_core::measurement::RangeUnit;
use rapi::link::{Health, TargetKind};

const NJ_PER_WH: i128 = 3_600_000_000_000;
const NJ_PER_MWH: i128 = NJ_PER_WH / 1_000;

/// (nJ, ms) by the counters of this run; before 0 is in the run before.
type Point = (i128, i128);

#[derive(Clone, Copy, Debug)]
struct InForce {
    value: LimitValue,
    /// Where it begins, nJ or ms: when it was set, else at the plug-in it waits for.
    from: Option<i128>,
    reached: bool,
    /// The previous run set it during a session; by a value of the car, this run too.
    of_a_session: bool,
}

/// What a case met at the starts of Nova (design D4, D5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Restarts {
    pub reached: usize,
    pub counting: usize,
    /// The saved session was behind the start of the limit.
    pub behind: usize,
    /// The first presence was an absence, and it ended the limit: of a session saved open, of one
    /// saved closed with the limit reached, or not reached.
    pub gone_open: usize,
    pub gone_reached: usize,
    pub gone_counting: usize,
    /// The first presence was an absence, and the limit waits for the plug-in.
    pub waits: usize,
}

impl Restarts {
    pub fn add(&mut self, more: &Restarts) {
        self.reached += more.reached;
        self.counting += more.counting;
        self.behind += more.behind;
        self.gone_open += more.gone_open;
        self.gone_reached += more.gone_reached;
        self.gone_counting += more.gone_counting;
        self.waits += more.waits;
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Limit {
    in_force: Option<InForce>,
    /// Where the open session began.
    session: Option<Point>,
    /// This run knows whether a vehicle is there.
    presence_known: bool,
    plug_ins: u32,
    /// How often a limit was reached.
    pub times_reached: usize,
    /// When a value of the car first reached one, in any run.
    pub first_by_the_car_ms: Option<u64>,
    pub restarts: Restarts,
}

fn now_at(c: &EnergyCounters) -> Point {
    (c.energy_nj.into(), c.charge_ms.into())
}

/// The coordinate that `value` counts, what one of its units is there, and its target; `None` for a
/// limit by a value of the car.
fn measure(value: LimitValue, (nj, ms): Point) -> Option<(i128, i128, u32)> {
    match value {
        LimitValue::DurationS(s) => Some((ms, 1_000, s)),
        LimitValue::EnergyWh(wh) => Some((nj, NJ_PER_WH, wh)),
        LimitValue::SocPct(_) | LimitValue::RangeKm(_) | LimitValue::RangeMi(_) => None,
    }
}

/// `asked` is the kind and unit of `reached`, with a target at or below its own.
fn asks_no_more(asked: LimitValue, reached: LimitValue) -> bool {
    match (asked, reached) {
        (LimitValue::SocPct(a), LimitValue::SocPct(r))
        | (LimitValue::RangeKm(a), LimitValue::RangeKm(r))
        | (LimitValue::RangeMi(a), LimitValue::RangeMi(r)) => a <= r,
        _ => false,
    }
}

impl Limit {
    /// A limit accepted now.
    pub fn set(&mut self, value: LimitValue, c: &EnergyCounters) {
        if self.is_asked_again(value) {
            return;
        }
        let from = self.session.and_then(|_| measure(value, now_at(c)));
        self.in_force = Some(InForce {
            value,
            from: from.map(|(at, _, _)| at),
            reached: false,
            of_a_session: is_by_the_car(value) && self.session.is_some(),
        });
    }

    /// The limit in force is reached, and `value` asks for no more (`m3-vehicle-data` D4).
    pub fn is_asked_again(&self, value: LimitValue) -> bool {
        self.in_force
            .is_some_and(|limit| limit.reached && asks_no_more(value, limit.value))
    }

    /// The answer to a limit by a value of the car, asked for now; `None` for one that counts.
    pub fn answer(
        &self,
        value: LimitValue,
        vehicle: &Vehicle,
        now_ms: u64,
    ) -> Option<Result<(), Rejected>> {
        let range = |unit, target| {
            let refused = Rejected::RangeOutOfRange {
                unit,
                min: 10,
                max: 1_000,
            };
            (10..=1_000).contains(&target).then_some(()).ok_or(refused)
        };
        let bounds = match value {
            LimitValue::DurationS(_) | LimitValue::EnergyWh(_) => return None,
            LimitValue::SocPct(1..=100) => Ok(()),
            LimitValue::SocPct(_) => Err(Rejected::SocOutOfRange {
                min_pct: 1,
                max_pct: 100,
            }),
            LimitValue::RangeKm(km) => range(RangeUnit::Km, km),
            LimitValue::RangeMi(mi) => range(RangeUnit::Mi, mi),
        };
        let allowed = self.is_asked_again(value) || vehicle.allows(value, now_ms);
        let unavailable = Err(Rejected::VehicleValueUnavailable);
        Some(bounds.and(if allowed { Ok(()) } else { unavailable }))
    }

    /// The car may have got to the target.
    pub fn judge(&mut self, vehicle: &Vehicle, now_ms: u64) {
        let Some(limit) = &mut self.in_force else {
            return;
        };
        if !limit.reached && vehicle.got_to(limit.value) {
            limit.reached = true;
            self.times_reached += 1;
            self.first_by_the_car_ms.get_or_insert(now_ms);
        }
    }

    pub fn clear(&mut self) {
        self.in_force = None;
    }

    /// Energy of the open session, whole Wh.
    pub fn session_wh(&self, c: &EnergyCounters) -> Option<i128> {
        let (from_nj, _) = self.session?;
        Some((now_at(c).0 - from_nj).div_euclid(NJ_PER_WH))
    }

    /// A resume was accepted, or mode Off was left.
    pub fn resumed(&mut self) {
        self.in_force = self.in_force.filter(|limit| !limit.reached);
    }

    pub fn reached(&self) -> bool {
        self.in_force.is_some_and(|limit| limit.reached)
    }

    /// Nova starts again with these copies.
    pub fn restart(&mut self, stored: &Stored) {
        let saved = stored.meter;
        self.presence_known = false;
        self.plug_ins = 0;
        self.session = saved.session_open.then(|| {
            let nj = i128::from(saved.session_mwh) * NJ_PER_MWH;
            (-nj, -i128::from(saved.session_time_s) * 1_000)
        });
        self.in_force = stored.limit.map(|limit| {
            let session = self.session.and_then(|at| measure(limit.value, at));
            let begins = session.map(|(start, unit, _)| start + i128::from(limit.from) * unit);
            self.restarts.behind += usize::from(!limit.reached && begins > Some(0));
            InForce {
                value: limit.value,
                from: begins.map(|at| at.min(0)),
                reached: limit.reached,
                of_a_session: limit.from > 0,
            }
        });
        match self.in_force {
            Some(limit) if limit.reached => self.restarts.reached += 1,
            Some(_) => self.restarts.counting += 1,
            None => {}
        }
    }

    /// The unplugs: a session that ends, and the first presence of a run (design D4).
    fn follow_presence(&mut self, c: &EnergyCounters) {
        let first = !self.presence_known && c.presence.is_some();
        self.presence_known |= first;
        let plugged_in = std::mem::replace(&mut self.plug_ins, c.plug_ins) != c.plug_ins;
        let vehicle = c.presence == Some(true);
        let gone = c.presence == Some(false);
        if self.session.is_some() && (gone || plugged_in) {
            self.session = None;
            self.restarts.gone_open += usize::from(first && self.in_force.is_some());
            self.in_force = None;
        } else if first && gone {
            match self.in_force {
                Some(limit) if limit.reached => self.restarts.gone_reached += 1,
                Some(limit) if limit.of_a_session => self.restarts.gone_counting += 1,
                Some(_) => self.restarts.waits += 1,
                None => {}
            }
            self.in_force = self.in_force.filter(|l| !l.reached && !l.of_a_session);
        }
        if vehicle && self.session.is_none() {
            let at_plug_in = c.at_plug_in.filter(|_| plugged_in);
            let at_plug_in = at_plug_in.map(|(nj, ms)| (nj.into(), ms.into()));
            self.session = Some(at_plug_in.unwrap_or(now_at(c)));
        }
    }

    /// After every call into the charger and its events.
    pub fn follow(&mut self, ch: &Charger, now_ms: u64, vehicle: &Vehicle) {
        let state = ch.state(now_ms);
        let c = state.energy;
        let plugged_in = c.plug_ins != self.plug_ins;
        self.follow_presence(&c);
        self.judge(vehicle, now_ms);
        let closed = state.closed.contains(Gate::SessionLimit);
        let view = ch.session_limit();
        assert_eq!(
            view.map(|v| v.limit.value),
            self.in_force.map(|limit| limit.value),
            "at {now_ms}"
        );
        let (Some(limit), Some(view)) = (&mut self.in_force, view) else {
            assert!(!closed, "at {now_ms}: closed without a limit");
            return;
        };
        if let Some((from, _, _)) = self.session.and_then(|at| measure(limit.value, at)) {
            limit.from.get_or_insert(from);
        }
        if let Some((now, unit, target)) = measure(limit.value, now_at(&c)) {
            let used = (now - limit.from.unwrap_or(now)) / unit;
            let was_reached = limit.reached;
            // The core counts whole units from a whole unit: one less than the target may do.
            if limit.reached || used >= i128::from(target) {
                assert!(closed, "open at {now_ms}, {used} of {limit:?}");
                limit.reached = true;
            } else if used + 1 >= i128::from(target) {
                limit.reached = closed;
            } else {
                assert!(!closed, "closed at {now_ms}, {used} of {limit:?}");
            }
            self.times_reached += usize::from(limit.reached && !was_reached);
            let expected = if limit.reached {
                i128::from(target)
            } else {
                used
            };
            assert!((i128::from(view.used) - expected).abs() <= 1, "{view:?}");
            assert!(view.used <= target);
        } else {
            assert_eq!(closed, limit.reached, "at {now_ms}: {limit:?}, {vehicle:?}");
            let from = u32::from(limit.of_a_session);
            assert_eq!((view.limit.from, view.used), (from, 0), "at {now_ms}");
        }
        assert_eq!(view.limit.reached, limit.reached, "at {now_ms}");
        if limit.reached {
            assert!(
                c.presence != Some(false) && !plugged_in,
                "at {now_ms}: a plug-in finds the limit reached"
            );
            // The link uses a target of this synchronisation only. The one from before a cut stays
            // there when a command reaches the limit during the cut.
            let link = ch.link();
            let usable = link.health() == Health::Up;
            let target = link
                .target_in_force()
                .filter(|t| usable && t.generation == link.snapshot().sync_generation);
            let target = target.map(|t| t.kind);
            assert!(
                state.requested == ControllerTarget::Pause
                    && !matches!(target, Some(TargetKind::Run { .. })),
                "{target:?} at {now_ms} with the session limit reached"
            );
        }
    }
}
