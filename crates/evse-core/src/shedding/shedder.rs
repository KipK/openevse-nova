//! The `LoadShedding` cap (design D3 to D6).
//!
//! The cap in force is one number that lasts. Each turn moves it only as far as the readings
//! prove: down at once over a limit, down after 7 s otherwise, up only on the receipt of a
//! reading, when every reading of the rise filter time allowed it, two of each input at least.
//! The fallback and the retained readings act on the output.

use core::array;

use super::ev_current::EvCurrent;
use super::inputs::{GridInput, GridInputs, InputStatus};
use super::window::{Window, NO_LIMIT_MA};
use super::{Fallback, Settings};
use crate::constraints::{CapState, MIN_CHARGE_MA};
use crate::measurement::{Quantity, RawReading};
use rapi::link::Observed;

/// The fallback only lowers the cap in force, to this at most.
const FALLBACK_CAP_MA: u32 = MIN_CHARGE_MA;
/// Without an overload a fall waits this long, the time `$GG` needs to catch up; a rise waits
/// at least as long.
const HOLD_S: u16 = 7;
/// The hold time in whole seconds, plus the one it starts in.
const HIGH_BUCKETS: usize = HOLD_S as usize + 1;
/// The rise filter time is cut in this many parts...
const RISE_PARTS: u64 = 8;
/// ... plus the one it starts in, so the window is W to 1.125 × W long, never less than W.
const LOW_BUCKETS: usize = RISE_PARTS as usize + 1;
/// Grid power and the three currents.
pub const INPUTS: usize = 4;

/// Why the fallback applies. With several causes the first of this order is reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    /// Enabled without any limit: what an unreadable record gives ([`Settings::UNREADABLE`]).
    SettingsUnreadable,
    /// No topic for the limits that are set, or MQTT is off.
    NoSource,
    InputMissing,
    InputError,
    InputStale,
    WaitingReadings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheddingState {
    Off,
    /// Every needed input is live.
    Active,
    Fallback {
        kind: Fallback,
        reason: Reason,
    },
}

/// What the state shows beside the cap, which is in the resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SheddingStatus {
    pub state: SheddingState,
    /// The power limit in use, the dynamic one included; `None` when its input is not needed.
    pub power_limit_w: Option<u32>,
}

impl SheddingStatus {
    const OFF: SheddingStatus = SheddingStatus {
        state: SheddingState::Off,
        power_limit_w: None,
    };
}

/// One needed input as shown to the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputView {
    pub status: InputStatus,
    /// (thousandths of the unit, receive time): the retained reading while it lowers the cap,
    /// else the newest valid live one.
    pub reading: Option<(i32, u64)>,
    /// The retained reading of this input lowers the cap.
    pub retained: bool,
}

/// What one evaluation needs from the charger.
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    pub now_ms: u64,
    /// See [`EvCurrent::record`].
    pub meter: Option<Observed<i32>>,
    /// The current asked of the controller, 0 while Nova holds the charge paused.
    pub commanded_ma: u32,
    /// The effective grid voltage.
    pub voltage_mv: u32,
    /// Phases of the charger, 1 or 3.
    pub phases: u8,
}

/// The limit one input is held to.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Limit {
    Power { limit_mw: i64, mv_phases: i64 },
    Current { limit_ma: i64 },
}

impl Limit {
    pub(crate) fn power(limit_mw: i64, voltage_mv: u32, phases: u8) -> Limit {
        Limit::Power {
            limit_mw,
            mv_phases: i64::from(voltage_mv.max(1)) * phase_count(phases) as i64,
        }
    }

    fn exceeded(self, value_milli: i32) -> bool {
        match self {
            Limit::Power { limit_mw, .. } => i64::from(value_milli) > limit_mw,
            Limit::Current { limit_ma } => i64::from(value_milli.unsigned_abs()) > limit_ma,
        }
    }

    /// The highest vehicle current that keeps the limit, if the vehicle drew `ev_ma` within
    /// this reading. Rounded down. No overflow: the products stay under 2^53.
    pub(crate) fn cap_ma(self, value_milli: i32, ev_ma: u32) -> u32 {
        let ev_ma = i64::from(ev_ma);
        let cap_ma = match self {
            Limit::Power {
                limit_mw,
                mv_phases,
            } => {
                let headroom_mw = limit_mw - i64::from(value_milli);
                ev_ma + (headroom_mw * 1000).div_euclid(mv_phases)
            }
            // A breaker sees the magnitude, and the sign of a meter is not known: the house
            // counts for at least 0, so the cap is at most the limit.
            Limit::Current { limit_ma } => {
                limit_ma - (i64::from(value_milli.unsigned_abs()) - ev_ma).max(0)
            }
        };
        // `NO_LIMIT_MA` is not a cap.
        cap_ma.clamp(0, i64::from(NO_LIMIT_MA) - 1) as u32
    }
}

/// The lowest cap of the running inputs, [`NO_LIMIT_MA`] without any.
struct Caps {
    /// With the lowest vehicle current.
    low_ma: u32,
    /// Idem, from the reading before the newest one of each input.
    before_ma: u32,
    /// With the highest vehicle current.
    high_ma: u32,
    /// Idem, of the inputs over their limit alone.
    over_ma: u32,
}

/// See the module documentation. Owner: the charger, one task.
#[derive(Clone, Debug)]
pub struct Shedder {
    settings: Settings,
    inputs: GridInputs,
    ev: EvCurrent,
    /// The cap in force, [`NO_LIMIT_MA`] until there is one.
    cap_ma: u32,
    /// The caps computed with the lowest vehicle current: a rise needs all of them, and the
    /// newest reading but one of each input.
    lows: Window<LOW_BUCKETS>,
    /// Width of a bucket of `lows`.
    low_bucket_ms: u64,
    /// The caps computed with the highest vehicle current: a fall needs all of them.
    highs: Window<HIGH_BUCKETS>,
    /// The output was under the J1772 minimum, retained readings apart: shedding itself paused.
    stopped: bool,
    /// The cap in force, or the fallback, before the retained readings.
    output: CapState,
    /// The lowest cap of the retained readings.
    retained_ma: [u32; INPUTS],
    status: SheddingStatus,
}

impl Default for Shedder {
    fn default() -> Self {
        Shedder::new()
    }
}

impl Shedder {
    /// Shedding disabled, no reading.
    pub fn new() -> Shedder {
        Shedder {
            settings: Settings::DISABLED,
            inputs: GridInputs::new(),
            ev: EvCurrent::default(),
            cap_ma: NO_LIMIT_MA,
            lows: Window::EMPTY,
            low_bucket_ms: 0,
            highs: Window::EMPTY,
            stopped: false,
            output: CapState::Absent,
            retained_ma: [NO_LIMIT_MA; INPUTS],
            status: SheddingStatus::OFF,
        }
    }

    /// The installer's settings, a level: they act from the next evaluation.
    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }

    /// The readings of one snapshot; see [`GridInputs::observe`]. Followed while disabled too.
    pub fn observe(
        &mut self,
        rev: u32,
        configured: u16,
        readings: &[Option<RawReading>; Quantity::COUNT],
    ) {
        let delay_s = self.settings.refresh_delay_s;
        self.inputs
            .observe(rev, configured, readings, delay_s, &self.ev);
    }

    /// Moves the cap in force to `t.now_ms`. [`Shedder::cap`] and [`Shedder::status`] then give
    /// the result.
    pub fn evaluate(&mut self, t: &Turn) {
        let ev = self.ev.record(t.now_ms, t.meter, t.commanded_ma);
        self.inputs
            .evaluate(t.now_ms, self.settings.refresh_delay_s, ev);
        if !self.settings.enabled {
            self.reset_cap();
            return;
        }

        let needed = self.needed(t.phases);
        let reason = self.fallback_reason(&needed);
        let live = reason.is_none();
        let caps = self.caps(&needed, t);
        let retained_ma = array::from_fn(|i| match needed[i].and_then(|input| input.retained()) {
            Some(r) => self.limit(i, t).cap_ma(r.value_milli, r.ev_high_ma),
            None => NO_LIMIT_MA,
        });
        let power_limit_w = needed[0].map(|_| self.power_limit_w());

        let measured = needed.iter().flatten().any(|input| input.is_fresh());
        self.move_cap(t, &caps, live, measured);
        self.set_output(t.now_ms, live);
        self.retained_ma = retained_ma;
        self.status = SheddingStatus {
            state: match reason {
                None => SheddingState::Active,
                Some(reason) => SheddingState::Fallback {
                    kind: self.settings.fallback,
                    reason,
                },
            },
            power_limit_w,
        };
    }

    /// Everything but the settings, the inputs and the vehicle's current, as in
    /// [`Shedder::new`]. In place: a second `Shedder` is too large for the stack of core 1.
    fn reset_cap(&mut self) {
        // Every field is named, so a new one cannot be forgotten here.
        let Shedder {
            settings: _,
            inputs: _,
            ev: _,
            cap_ma,
            lows,
            low_bucket_ms,
            highs,
            stopped,
            output,
            retained_ma,
            status,
        } = self;
        *cap_ma = NO_LIMIT_MA;
        *lows = Window::EMPTY;
        *low_bucket_ms = 0;
        *highs = Window::EMPTY;
        *stopped = false;
        *output = CapState::Absent;
        *retained_ma = [NO_LIMIT_MA; INPUTS];
        *status = SheddingStatus::OFF;
    }

    /// What the needed inputs allow at `t`.
    fn caps(&self, needed: &[Option<&GridInput>; INPUTS], t: &Turn) -> Caps {
        // The vehicle may draw all it is told while nothing tells.
        let unseen_ma = if self.ev.is_silent(t.now_ms) {
            t.commanded_ma
        } else {
            0
        };
        let mut caps = Caps {
            low_ma: NO_LIMIT_MA,
            before_ma: NO_LIMIT_MA,
            high_ma: NO_LIMIT_MA,
            over_ma: NO_LIMIT_MA,
        };
        for (i, input) in needed.iter().enumerate() {
            // A waiting input lowers too; a stale one moves nothing (INV1).
            let Some(input) =
                input.filter(|i| matches!(i.status(), InputStatus::Live | InputStatus::Waiting))
            else {
                continue;
            };
            let Some(reading) = input.newest() else {
                continue;
            };
            let limit = self.limit(i, t);
            let value = reading.value_milli;
            caps.low_ma = caps.low_ma.min(limit.cap_ma(value, reading.ev.low_ma));
            let (before_milli, before_low_ma) = input.before();
            caps.before_ma = caps
                .before_ma
                .min(limit.cap_ma(before_milli, before_low_ma));
            if limit.exceeded(value) {
                let cap_ma = limit.cap_ma(value, reading.ev.high_ma);
                caps.over_ma = caps.over_ma.min(cap_ma);
                caps.high_ma = caps.high_ma.min(cap_ma);
            } else {
                let ev_ma = reading.ev.high_ma.max(unseen_ma);
                caps.high_ma = caps.high_ma.min(limit.cap_ma(value, ev_ma));
            }
        }
        caps
    }

    /// Moves the cap in force (D4.3, D6). `live`: every needed input is. `measured`: this turn
    /// took a reading of one of them.
    fn move_cap(&mut self, t: &Turn, caps: &Caps, live: bool, measured: bool) {
        // The second in which shedding starts is not a whole one: it allows no fall yet.
        let known = !self.highs.is_empty();
        let held_high = if known { caps.high_ma } else { NO_LIMIT_MA };
        self.highs.push(t.now_ms / 1000, held_high, u32::max);
        let low_bucket_ms = u64::from(self.settings.rise_filter_s.max(HOLD_S)) * 1000 / RISE_PARTS;
        if low_bucket_ms != self.low_bucket_ms {
            self.low_bucket_ms = low_bucket_ms;
            self.restart_rise(t.now_ms);
        }

        if live && self.stopped {
            // A restart never waits for the rise filter (owner, Q9): the relay is open, so the
            // vehicle's current is known.
            self.cap_ma = caps.low_ma;
            return;
        }
        if live {
            self.push_low(t.now_ms, caps.low_ma);
            // Only a measurement raises the cap (owner, 2026-12-22), and it confirms an earlier
            // one of each input: a single reading can show a dip that `$GG` never does.
            if measured {
                let agreed = self.lows.values().fold(caps.before_ma, u32::min);
                self.cap_ma = self.cap_ma.max(agreed);
            }
        }
        let paused = t.commanded_ma == 0;
        let held = if paused {
            caps.high_ma
        } else {
            self.highs.values().max().unwrap_or(NO_LIMIT_MA)
        };
        self.cap_ma = self.cap_ma.min(caps.over_ma).min(held);
        if !live {
            self.cap_ma = self.cap_ma.min(FALLBACK_CAP_MA);
        }
    }

    /// The output from the cap in force, and what a shedding stop does to the rise filter.
    fn set_output(&mut self, now_ms: u64, live: bool) {
        self.output = match (live, self.settings.fallback) {
            (true, _) if self.cap_ma == NO_LIMIT_MA => CapState::Absent,
            (true, _) => CapState::Fresh {
                value_ma: self.cap_ma,
            },
            (false, Fallback::Min) => CapState::Stale {
                value_ma: self.cap_ma,
            },
            // On the output only: `min` stored later gives the cap in force, not 0.
            (false, Fallback::Stop) => CapState::Stale { value_ma: 0 },
        };
        let was_stopped = self.stopped;
        self.stopped = self.output.value_ma().is_some_and(|ma| ma < MIN_CHARGE_MA);
        if was_stopped || self.stopped {
            // Rises wait for the whole filter from the end of the stop.
            self.restart_rise(now_ms);
        } else if !live {
            self.push_low(now_ms, self.cap_ma);
        }
    }

    /// The cap for the resolver, retained readings included: they only lower it (INV2).
    pub fn cap(&self) -> CapState {
        let retained_ma = self
            .retained_ma
            .iter()
            .copied()
            .min()
            .unwrap_or(NO_LIMIT_MA);
        if !self.lowers(retained_ma) {
            return self.output;
        }
        match self.output {
            CapState::Stale { .. } => CapState::Stale {
                value_ma: retained_ma,
            },
            CapState::Fresh { .. } | CapState::Absent => CapState::Fresh {
                value_ma: retained_ma,
            },
        }
    }

    pub fn status(&self) -> SheddingStatus {
        self.status
    }

    /// The inputs and the vehicle's current as of the last evaluation, for solar charging.
    pub fn measured(&self) -> (&GridInputs, &EvCurrent) {
        (&self.inputs, &self.ev)
    }

    /// The needed inputs: grid power, then L1, L2 and L3. `None` for one not needed.
    pub fn inputs(&self, phases: u8) -> [Option<InputView>; INPUTS] {
        let needed = self.needed(phases);
        array::from_fn(|i| {
            let input = needed[i].filter(|_| self.settings.enabled)?;
            let retained = input
                .retained()
                .filter(|_| self.lowers(self.retained_ma[i]));
            Some(InputView {
                status: input.status(),
                reading: match retained {
                    Some(r) => Some((r.value_milli, r.received_at_ms)),
                    None => input.newest().map(|r| (r.value_milli, r.received_at_ms)),
                },
                retained: retained.is_some(),
            })
        })
    }

    fn lowers(&self, retained_ma: u32) -> bool {
        retained_ma < self.output.value_ma().unwrap_or(NO_LIMIT_MA)
    }

    /// The inputs that the limits set need (D3), in the order of [`Shedder::inputs`]. One without
    /// a topic is missing, not optional: a limit that cannot be checked is not ignored (owner,
    /// F1). None at all when no topic of any of them is configured: there is no source.
    fn needed(&self, phases: u8) -> [Option<&GridInput>; INPUTS] {
        let by_power = self.settings.power_limit_w > 0;
        let by_current = self.settings.current_limit_ma > 0;
        let three = by_current && phase_count(phases) == 3;
        let [l1, l2, l3] = self.inputs.currents();
        let needed = [
            by_power.then_some(self.inputs.power()),
            by_current.then_some(l1),
            three.then_some(l2),
            three.then_some(l3),
        ];
        let missing = |input: &&GridInput| input.status() == InputStatus::Missing;
        if needed.iter().flatten().all(missing) {
            [None; INPUTS]
        } else {
            needed
        }
    }

    /// The limit of the input at `i` of [`Shedder::needed`].
    fn limit(&self, i: usize, t: &Turn) -> Limit {
        if i == 0 {
            let limit_mw = i64::from(self.power_limit_w()) * 1000;
            Limit::power(limit_mw, t.voltage_mv, t.phases)
        } else {
            Limit::Current {
                limit_ma: i64::from(self.settings.current_limit_ma),
            }
        }
    }

    fn power_limit_w(&self) -> u32 {
        let configured_w = self.settings.power_limit_w;
        self.inputs
            .dynamic_limit_w()
            .map_or(configured_w, |w| w.min(configured_w))
    }

    fn fallback_reason(&self, needed: &[Option<&GridInput>; INPUTS]) -> Option<Reason> {
        if self.settings.power_limit_w == 0 && self.settings.current_limit_ma == 0 {
            return Some(Reason::SettingsUnreadable);
        }
        if needed.iter().all(Option::is_none) {
            return Some(Reason::NoSource);
        }
        not_live(needed)
    }

    fn push_low(&mut self, now_ms: u64, cap_ma: u32) {
        self.lows
            .push(now_ms / self.low_bucket_ms, cap_ma, u32::min);
    }

    /// No rise above the cap in force before a whole filter time.
    fn restart_rise(&mut self, now_ms: u64) {
        self.lows = Window::EMPTY;
        self.push_low(now_ms, self.cap_ma);
    }
}

/// Why one of the needed inputs is not live, `None` when all are.
pub(crate) fn not_live(needed: &[Option<&GridInput>]) -> Option<Reason> {
    needed
        .iter()
        .flatten()
        .filter_map(|input| match input.status() {
            InputStatus::Live => None,
            InputStatus::Missing => Some(Reason::InputMissing),
            InputStatus::Error => Some(Reason::InputError),
            InputStatus::Stale => Some(Reason::InputStale),
            InputStatus::Waiting => Some(Reason::WaitingReadings),
        })
        .min()
}

fn phase_count(phases: u8) -> usize {
    if phases >= 3 {
        3
    } else {
        1
    }
}
