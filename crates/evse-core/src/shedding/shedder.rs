//! The `LoadShedding` cap (design D3 to D6).
//!
//! The cap in force is one number that lasts. Each turn moves it only as far as the readings
//! prove: down at once over a limit, down after 7 s otherwise, up only when every reading of the
//! rise filter time allowed it. The fallback and the retained readings act on the output.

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
/// ... plus the one it starts in, so a rise waits between W and 1.125 × W, never less.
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
    /// The power limit in use, the dynamic one included; `None` while it is not active.
    pub power_limit_w: Option<u32>,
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
enum Limit {
    Power { limit_mw: i64, mv_phases: i64 },
    Current { limit_ma: i64 },
}

impl Limit {
    fn exceeded(self, value_milli: i32) -> bool {
        match self {
            Limit::Power { limit_mw, .. } => i64::from(value_milli) > limit_mw,
            Limit::Current { limit_ma } => i64::from(value_milli.unsigned_abs()) > limit_ma,
        }
    }

    /// The highest vehicle current that keeps the limit, if the vehicle drew `ev_ma` within
    /// this reading. Rounded down. No overflow: the products stay under 2^53.
    fn cap_ma(self, value_milli: i32, ev_ma: u32) -> u32 {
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

/// See the module documentation. Owner: the charger, one task.
#[derive(Clone, Copy, Debug)]
pub struct Shedder {
    settings: Settings,
    inputs: GridInputs,
    ev: EvCurrent,
    /// The cap in force, [`NO_LIMIT_MA`] until there is one.
    cap_ma: u32,
    /// The caps computed with the lowest vehicle current: a rise needs all of them.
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
            status: SheddingStatus {
                state: SheddingState::Off,
                power_limit_w: None,
            },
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
        configured: u8,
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
            *self = Shedder {
                settings: self.settings,
                inputs: self.inputs,
                ev: self.ev,
                ..Shedder::new()
            };
            return;
        }

        let limits = self.limits(t);
        let reason = self.fallback_reason(&limits);
        let live = reason.is_none();
        let paused = t.commanded_ma == 0;
        // The vehicle may draw all it is told while nothing tells.
        let unseen_ma = if self.ev.is_silent(t.now_ms) {
            t.commanded_ma
        } else {
            0
        };

        let mut low = NO_LIMIT_MA;
        let mut high = NO_LIMIT_MA;
        let mut over = NO_LIMIT_MA;
        for (input, limit) in self.needed(&limits) {
            // A waiting input lowers too; a stale one moves nothing (INV1).
            let running = matches!(input.status(), InputStatus::Live | InputStatus::Waiting);
            let Some(reading) = input.newest().filter(|_| running) else {
                continue;
            };
            let value = reading.value_milli;
            low = low.min(limit.cap_ma(value, reading.ev.low_ma));
            if limit.exceeded(value) {
                let cap = limit.cap_ma(value, reading.ev.high_ma);
                over = over.min(cap);
                high = high.min(cap);
            } else {
                high = high.min(limit.cap_ma(value, reading.ev.high_ma.max(unseen_ma)));
            }
        }

        // The second in which shedding starts is not a whole one: it allows no fall yet.
        let known = !self.highs.is_empty();
        let held_high = if known { high } else { NO_LIMIT_MA };
        self.highs.push(t.now_ms / 1000, held_high, u32::max);
        let low_bucket_ms = u64::from(self.settings.rise_filter_s.max(HOLD_S)) * 1000 / RISE_PARTS;
        if low_bucket_ms != self.low_bucket_ms {
            self.low_bucket_ms = low_bucket_ms;
            self.restart_rise(t.now_ms);
        }

        if live && self.stopped {
            // A restart never waits for the rise filter (owner, Q9): the relay is open, so the
            // vehicle's current is known.
            self.cap_ma = low;
        } else {
            if live {
                self.push_low(t.now_ms, low);
                let agreed = self.lows.values().min().unwrap_or(NO_LIMIT_MA);
                self.cap_ma = self.cap_ma.max(agreed);
            }
            let held = if paused {
                high
            } else {
                self.highs.values().max().unwrap_or(NO_LIMIT_MA)
            };
            self.cap_ma = self.cap_ma.min(over).min(held);
        }
        if !live {
            self.cap_ma = self.cap_ma.min(FALLBACK_CAP_MA);
        }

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
            self.restart_rise(t.now_ms);
        } else if !live {
            self.push_low(t.now_ms, self.cap_ma);
        }

        self.retained_ma = array::from_fn(|i| {
            let (Some(limit), Some(r)) = (limits[i], self.input(i).retained()) else {
                return NO_LIMIT_MA;
            };
            limit.cap_ma(r.value_milli, r.ev_high_ma)
        });
        self.status = SheddingStatus {
            state: match reason {
                None => SheddingState::Active,
                Some(reason) => SheddingState::Fallback {
                    kind: self.settings.fallback,
                    reason,
                },
            },
            power_limit_w: limits[0].map(|_| self.power_limit_w()),
        };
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

    /// The needed inputs: grid power, then L1, L2 and L3. `None` for one not needed.
    pub fn inputs(&self, phases: u8) -> [Option<InputView>; INPUTS] {
        let needed = self.needed_mask(phases);
        array::from_fn(|i| {
            let input = self.input(i);
            let retained = input
                .retained()
                .filter(|_| self.lowers(self.retained_ma[i]));
            (self.settings.enabled && needed[i]).then(|| InputView {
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

    fn input(&self, i: usize) -> &GridInput {
        match i.checked_sub(1).and_then(|l| self.inputs.currents().get(l)) {
            Some(current) => current,
            None => self.inputs.power(),
        }
    }

    /// The inputs the active limits need (D3). A limit is active when its value is set and one
    /// of its topics is configured; its other topics are then missing, not optional.
    fn needed_mask(&self, phases: u8) -> [bool; INPUTS] {
        let configured = |input: &GridInput| input.status() != InputStatus::Missing;
        let phases = phase_count(phases);
        let power = self.settings.power_limit_w > 0 && configured(self.inputs.power());
        let current = self.settings.current_limit_ma > 0
            && self.inputs.currents().iter().take(phases).any(configured);
        array::from_fn(|i| {
            if i == 0 {
                power
            } else {
                current && i <= phases
            }
        })
    }

    fn power_limit_w(&self) -> u32 {
        let configured_w = self.settings.power_limit_w;
        self.inputs
            .dynamic_limit_w()
            .map_or(configured_w, |w| w.min(configured_w))
    }

    fn limits(&self, t: &Turn) -> [Option<Limit>; INPUTS] {
        let needed = self.needed_mask(t.phases);
        let power = Limit::Power {
            limit_mw: i64::from(self.power_limit_w()) * 1000,
            mv_phases: i64::from(t.voltage_mv.max(1)) * phase_count(t.phases) as i64,
        };
        let current = Limit::Current {
            limit_ma: i64::from(self.settings.current_limit_ma),
        };
        array::from_fn(|i| needed[i].then_some(if i == 0 { power } else { current }))
    }

    fn needed<'a>(
        &'a self,
        limits: &'a [Option<Limit>; INPUTS],
    ) -> impl Iterator<Item = (&'a GridInput, Limit)> {
        limits
            .iter()
            .enumerate()
            .filter_map(|(i, limit)| limit.map(|limit| (self.input(i), limit)))
    }

    fn fallback_reason(&self, limits: &[Option<Limit>; INPUTS]) -> Option<Reason> {
        if self.settings.power_limit_w == 0 && self.settings.current_limit_ma == 0 {
            return Some(Reason::SettingsUnreadable);
        }
        if limits.iter().all(Option::is_none) {
            return Some(Reason::NoSource);
        }
        self.needed(limits)
            .filter_map(|(input, _)| match input.status() {
                InputStatus::Live => None,
                InputStatus::Missing => Some(Reason::InputMissing),
                InputStatus::Error => Some(Reason::InputError),
                InputStatus::Stale => Some(Reason::InputStale),
                InputStatus::Waiting => Some(Reason::WaitingReadings),
            })
            .min()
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

fn phase_count(phases: u8) -> usize {
    if phases >= 3 {
        3
    } else {
        1
    }
}
