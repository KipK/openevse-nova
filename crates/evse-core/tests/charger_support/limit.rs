//! The session limit as it must be (change `m2-session-limits`, group 1): from the accepted
//! commands, the resume decisions and the published counters, never from the limit of the core.
use evse_core::charger::{Charger, EnergyCounters, LimitValue};
use evse_core::constraints::Gate;

const NJ_PER_WH: u64 = 3_600_000_000_000;

#[derive(Clone, Copy, Debug)]
struct InForce {
    value: LimitValue,
    /// The counters where it begins: when it was set, else at the plug-in it waits for.
    from: Option<(u64, u64)>,
    reached: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Limit {
    in_force: Option<InForce>,
    vehicle: bool,
    plug_ins: u32,
    /// How often a limit was reached.
    pub times_reached: usize,
}

fn now_at(c: &EnergyCounters) -> (u64, u64) {
    (c.energy_nj, c.charge_ms)
}

impl Limit {
    pub fn set(&mut self, value: LimitValue, c: &EnergyCounters) {
        self.in_force = Some(InForce {
            value,
            from: (c.presence == Some(true)).then(|| now_at(c)),
            reached: false,
        });
    }

    pub fn clear(&mut self) {
        self.in_force = None;
    }

    /// A resume was accepted, or mode Off was left.
    pub fn resumed(&mut self) {
        self.in_force = self.in_force.filter(|limit| !limit.reached);
    }

    pub fn reached(&self) -> bool {
        self.in_force.is_some_and(|limit| limit.reached)
    }

    /// After every call into the charger and its events.
    pub fn follow(&mut self, ch: &Charger, now_ms: u64) {
        let state = ch.state(now_ms);
        let c = state.energy;
        let vehicle = c.presence == Some(true);
        let left = self.vehicle && (!vehicle || c.plug_ins != self.plug_ins);
        self.vehicle = vehicle;
        self.plug_ins = c.plug_ins;
        if left {
            self.in_force = None;
        }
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
        if vehicle {
            limit.from.get_or_insert(c.at_plug_in.unwrap_or(now_at(&c)));
        }
        let (from_nj, from_ms) = limit.from.unwrap_or(now_at(&c));
        let (used, unit, target) = match limit.value {
            LimitValue::DurationS(s) => (c.charge_ms - from_ms, 1_000, s),
            LimitValue::EnergyWh(wh) => (c.energy_nj - from_nj, NJ_PER_WH, wh),
        };
        let was_reached = limit.reached;
        // The core counts whole units from a whole unit: one less than the target may do.
        if limit.reached || used / unit >= u64::from(target) {
            assert!(closed, "open at {now_ms}, {used} of {limit:?}");
            limit.reached = true;
        } else if used / unit + 1 >= u64::from(target) {
            limit.reached = closed;
        } else {
            assert!(!closed, "closed at {now_ms}, {used} of {limit:?}");
        }
        self.times_reached += usize::from(limit.reached && !was_reached);
        assert_eq!(view.limit.reached, limit.reached, "at {now_ms}");
        let expected = if limit.reached {
            u64::from(target)
        } else {
            used / unit
        };
        assert!(u64::from(view.used).abs_diff(expected) <= 1, "{view:?}");
        assert!(view.used <= target);
    }
}
