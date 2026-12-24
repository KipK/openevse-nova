//! The session limit (change `m2-session-limits`, design D1 to D3): a charging time or an energy
//! of the session after which Nova pauses the charge. A convenience, not a protection.
//!
//! Owner: [`UserState`](super::user::UserState), under its settings revision. Counting is worked
//! out from the session of the energy tracker, never stored: only setting, reaching and ending
//! change the limit.
use super::energy::Session;
use super::types::{
    LimitValue, Rejected, SessionLimit, SESSION_LIMIT_MAX_S, SESSION_LIMIT_MAX_WH,
    SESSION_LIMIT_MIN_S, SESSION_LIMIT_MIN_WH,
};

impl LimitValue {
    pub(super) fn check(self) -> Result<(), Rejected> {
        match self {
            LimitValue::DurationS(SESSION_LIMIT_MIN_S..=SESSION_LIMIT_MAX_S)
            | LimitValue::EnergyWh(SESSION_LIMIT_MIN_WH..=SESSION_LIMIT_MAX_WH) => Ok(()),
            LimitValue::DurationS(_) => Err(Rejected::DurationOutOfRange {
                min_s: SESSION_LIMIT_MIN_S,
                max_s: SESSION_LIMIT_MAX_S,
            }),
            LimitValue::EnergyWh(_) => Err(Rejected::EnergyOutOfRange {
                min_wh: SESSION_LIMIT_MIN_WH,
                max_wh: SESSION_LIMIT_MAX_WH,
            }),
        }
    }

    /// The target, in the unit of its kind.
    fn target(self) -> u32 {
        match self {
            LimitValue::DurationS(target) | LimitValue::EnergyWh(target) => target,
        }
    }

    /// The session so far in the unit of this limit; 0 with no session.
    fn of(self, session: Option<Session>) -> u32 {
        session.map_or(0, |session| match self {
            LimitValue::DurationS(_) => session.charge_s,
            LimitValue::EnergyWh(_) => session.energy_wh,
        })
    }
}

impl SessionLimit {
    /// A limit that counts from now.
    pub(super) fn new(value: LimitValue, session: Option<Session>) -> SessionLimit {
        SessionLimit {
            value,
            from: value.of(session),
            reached: false,
        }
    }

    /// Counted since the limit was set, at most the target. All of it once reached: that is a fact
    /// of the past.
    pub(super) fn used(&self, session: Option<Session>) -> u32 {
        let target = self.value.target();
        if self.reached {
            return target;
        }
        self.value.of(session).saturating_sub(self.from).min(target)
    }

    /// Latches `reached` once the whole target is counted. After a restart the session may be
    /// behind the one that the limit counted from: it then counts again from there, in full (D5).
    pub(super) fn follow(&mut self, session: Option<Session>) {
        if session.is_some() && !self.reached {
            self.from = self.from.min(self.value.of(session));
        }
        self.reached = self.used(session) >= self.value.target();
    }
}
