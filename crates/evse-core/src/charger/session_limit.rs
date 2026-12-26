//! The session limit (change `m2-session-limits`, design D1 to D3): a charging time or an energy
//! of the session after which Nova pauses the charge, or a state of charge or a range of the car
//! that it waits for (change `m3-vehicle-data`, design D4). A convenience, not a protection.
//!
//! Owner: [`UserState`](super::user::UserState), under its settings revision. Counting is worked
//! out from the session of the energy tracker, never stored: only setting, reaching and ending
//! change the limit. A limit by a value of the car counts nothing: [`Vehicle`] tells when the car
//! got there.
use core::mem::discriminant;

use super::energy::Session;
use super::types::{
    LimitValue, Rejected, SessionLimit, SESSION_LIMIT_MAX_RANGE, SESSION_LIMIT_MAX_S,
    SESSION_LIMIT_MAX_SOC_PCT, SESSION_LIMIT_MAX_WH, SESSION_LIMIT_MIN_RANGE, SESSION_LIMIT_MIN_S,
    SESSION_LIMIT_MIN_SOC_PCT, SESSION_LIMIT_MIN_WH,
};
use super::vehicle::Vehicle;
use crate::measurement::RangeUnit;

impl LimitValue {
    /// The bounds of its kind.
    pub(super) fn check(self) -> Result<(), Rejected> {
        let range_refused = |unit| Rejected::RangeOutOfRange {
            unit,
            min: SESSION_LIMIT_MIN_RANGE,
            max: SESSION_LIMIT_MAX_RANGE,
        };
        match self {
            LimitValue::DurationS(SESSION_LIMIT_MIN_S..=SESSION_LIMIT_MAX_S)
            | LimitValue::EnergyWh(SESSION_LIMIT_MIN_WH..=SESSION_LIMIT_MAX_WH)
            | LimitValue::SocPct(SESSION_LIMIT_MIN_SOC_PCT..=SESSION_LIMIT_MAX_SOC_PCT)
            | LimitValue::RangeKm(SESSION_LIMIT_MIN_RANGE..=SESSION_LIMIT_MAX_RANGE)
            | LimitValue::RangeMi(SESSION_LIMIT_MIN_RANGE..=SESSION_LIMIT_MAX_RANGE) => Ok(()),
            LimitValue::DurationS(_) => Err(Rejected::DurationOutOfRange {
                min_s: SESSION_LIMIT_MIN_S,
                max_s: SESSION_LIMIT_MAX_S,
            }),
            LimitValue::EnergyWh(_) => Err(Rejected::EnergyOutOfRange {
                min_wh: SESSION_LIMIT_MIN_WH,
                max_wh: SESSION_LIMIT_MAX_WH,
            }),
            LimitValue::SocPct(_) => Err(Rejected::SocOutOfRange {
                min_pct: SESSION_LIMIT_MIN_SOC_PCT,
                max_pct: SESSION_LIMIT_MAX_SOC_PCT,
            }),
            LimitValue::RangeKm(_) => Err(range_refused(RangeUnit::Km)),
            LimitValue::RangeMi(_) => Err(range_refused(RangeUnit::Mi)),
        }
    }

    /// The target, in the unit of its kind.
    fn target(self) -> u32 {
        match self {
            LimitValue::DurationS(target)
            | LimitValue::EnergyWh(target)
            | LimitValue::SocPct(target)
            | LimitValue::RangeKm(target)
            | LimitValue::RangeMi(target) => target,
        }
    }

    /// The session so far in the unit of this limit, 0 with no session; `None` for a limit by a
    /// value of the car, which counts nothing.
    fn counted(self, session: Option<Session>) -> Option<u32> {
        match self {
            LimitValue::DurationS(_) => Some(session.map_or(0, |session| session.charge_s)),
            LimitValue::EnergyWh(_) => Some(session.map_or(0, |session| session.energy_wh)),
            LimitValue::SocPct(_) | LimitValue::RangeKm(_) | LimitValue::RangeMi(_) => None,
        }
    }
}

impl SessionLimit {
    /// A limit that counts from now, or that remembers whether a vehicle is connected.
    pub(super) fn new(value: LimitValue, session: Option<Session>) -> SessionLimit {
        let connected = u32::from(session.is_some());
        SessionLimit {
            value,
            from: value.counted(session).unwrap_or(connected),
            reached: false,
        }
    }

    /// Counted since the limit was set, at most the target. All of it once reached: that is a fact
    /// of the past.
    pub(super) fn used(&self, session: Option<Session>) -> u32 {
        let target = self.value.target();
        match self.value.counted(session) {
            None => 0,
            Some(_) if self.reached => target,
            Some(counted) => counted.saturating_sub(self.from).min(target),
        }
    }

    /// Latches `reached` once the whole target is counted, or once the car got there. After a
    /// restart the session may be behind the one that the limit counted from: it then counts again
    /// from there, in full (D5).
    pub(super) fn follow(&mut self, session: Option<Session>, vehicle: &Vehicle) {
        let Some(counted) = self.value.counted(session) else {
            self.reached |= vehicle.got_to(self.value);
            return;
        };
        if session.is_some() && !self.reached {
            self.from = self.from.min(counted);
        }
        self.reached = self.used(session) >= self.value.target();
    }

    /// `value` asks again for this limit, by a value of the car and reached: the same kind and unit,
    /// a target at or below. It must change nothing, or an automation that repeats its limit would
    /// open the gate (change `m3-vehicle-data`, design D4).
    pub(super) fn is_asked_again(&self, value: LimitValue) -> bool {
        self.reached
            && value.counted(None).is_none()
            && discriminant(&value) == discriminant(&self.value)
            && value.target() <= self.value.target()
    }
}
