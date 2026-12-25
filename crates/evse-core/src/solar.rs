//! Solar charging (change `m2-solar-divert`). Pure, no transport. The refresh delay of the
//! readings is shared with load shedding and lives in [`crate::shedding::Settings`].
//!
//! [`Solar`] turns the readings that the shedder follows into the `Solar` cap: the current that
//! brings the grid power to an aim, or the solar power that is given (design D1). The cap falls at
//! the next reading, rises and starts on 60 s of readings (D3), and holds a running charge at 6 A
//! for the hold time when the sun or the readings are gone (D4, D5).

use crate::constraints::{CapState, MIN_CHARGE_MA};
use crate::shedding::ev_current::EvCurrent;
use crate::shedding::inputs::{GridInput, GridInputs, InputStatus};
use crate::shedding::shedder::{self, not_live, Limit};
use crate::shedding::window::{Window, NO_LIMIT_MA};

/// A start, a rise and the end of a hold need this much steady sun.
const STEADY_MS: u64 = 60_000;
const BUCKET_MS: u64 = 5_000;
/// The buckets of [`STEADY_MS`] plus the one it starts in, so the window is 60 to 65 s long.
const BUCKETS: usize = (STEADY_MS / BUCKET_MS) as usize + 1;
/// Battery first: the export that a battery with room takes for itself, W (design D2).
const BATTERY_FIRST_EXPORT_W: u32 = 200;
/// After a fall, the car may draw more than it is told for this long. The recorded range is cut at
/// what it is told, so its own high covers a slow car for 7 s only.
const FOLLOW_MS: u64 = 15_000;
/// A reading that is not enough but buys nothing is doubtful for this long: a fast meter shows a
/// car that begins to draw before `$GG` does, and the spare power looks gone (design D4).
/// A `$GG` that is lost proves the sun for as long (D1).
const DOUBT_MS: u64 = 15_000;
/// A car that draws less proves nothing about the sun.
const DRAWING_MA: u32 = 1_000;

/// What Nova follows to size the charge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reference {
    /// The grid meter: the power sent to the grid.
    Grid,
    /// A value that already is the solar power for the car, used as it is.
    SolarPower,
}

/// How a home battery shares the surplus. Effective with [`Reference::Grid`] only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Battery {
    None,
    BatteryFirst,
    CarFirst,
}

/// The installer's solar settings. Ranges are checked by `config`, not here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    pub reference: Reference,
    /// Grid power accepted to reach the minimum current, W.
    pub accepted_w: u32,
    /// How long a charge stays at the minimum without enough sun, s.
    pub hold_s: u16,
    pub battery: Battery,
}

impl Settings {
    /// Never set, or unreadable: the option is off.
    pub const DEFAULT: Settings = Settings {
        enabled: false,
        reference: Reference::Grid,
        accepted_w: 0,
        hold_s: 300,
        battery: Battery::None,
    };
}

impl Default for Settings {
    fn default() -> Settings {
        Settings::DEFAULT
    }
}

/// Why no reading can be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Mode Solar with the option off: no sun ever counts.
    OptionOff,
    /// A needed input is not live. Never [`shedder::Reason::SettingsUnreadable`].
    Input(shedder::Reason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The sun does not decide.
    Off,
    /// No charge: it starts after a steady surplus.
    Waiting,
    /// The cap follows the sun.
    Following,
    /// Not enough sun, or not for long enough yet: the charge stays at the minimum.
    Holding,
    /// A hold may run too ([`SolarStatus::hold_until_ms`]).
    NoData(Reason),
}

/// What the state shows beside the cap, which is in the resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SolarStatus {
    /// The option, whatever the mode.
    pub enabled: bool,
    pub state: State,
    /// When the hold that runs ends.
    pub hold_until_ms: Option<u64>,
    /// The live readings while the option is on, in every mode; else `None`.
    pub grid_power_w: Option<i32>,
    pub battery_power_w: Option<i32>,
    pub solar_power_w: Option<i32>,
}

/// Whether the current that Nova asks for can flow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charge {
    /// The controller sleeps, waits at boot, or its state is not known.
    None,
    /// Nova's own `$FE` or `$SB` has left, its outcome was not read yet.
    Starting,
    /// The controller was read awake, without a vehicle: the way of a wake goes through it too.
    NoVehicle,
    /// The controller was read awake, with a vehicle.
    Running,
}

/// What one evaluation needs from the charger.
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    pub now_ms: u64,
    /// The sun decides: mode Solar, or Scheduled outside the slots, without a Boost.
    pub selected: bool,
    /// The clock, the goal or the end of a Boost hands the charge over, not the user (change
    /// `m2-schedule-boost`, design D6): without enough sun in this turn it stops, without the hold.
    pub handed_over: bool,
    /// The current asked of the controller, 0 while Nova holds the charge paused.
    pub asked_ma: u32,
    pub charge: Charge,
    /// The effective grid voltage.
    pub voltage_mv: u32,
    /// Phases of the charger, 1 or 3.
    pub phases: u8,
}

/// What the targets are computed with. A change drops everything proven before it (INV13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Basis {
    reference: Reference,
    battery: Battery,
    accepted_w: u32,
    phases: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// The sun does not decide, or the option is off.
    Off,
    /// No charge. The cap is 0, or what 60 s of readings allowed.
    Waiting,
    /// A charge runs or starts under the cap.
    Following,
}

/// See the module documentation. Owner: the charger, one task.
#[derive(Clone, Debug)]
pub struct Solar {
    settings: Settings,
    selected: bool,
    phase: Phase,
    /// As of the last evaluation, `None` when every needed input is live.
    reason: Option<shedder::Reason>,
    basis: Basis,
    /// The voltage of the turn that took the newest needed reading.
    voltage_mv: u32,
    /// 0, or 6000 mA and more in whole amperes.
    cap_ma: u32,
    /// The last time the cap fell during a charge.
    lowered_ms: Option<u64>,
    /// The target of the last turn, computed with the lowest vehicle current, 0 without readings.
    low_ma: u32,
    /// The lowest of these targets, each until the next reading arrived: a rise needs all of them,
    /// and those since the reading before of each needed input.
    lows: Window<BUCKETS>,
    input_lows: [InputLows; 2],
    /// Receipt of the first enough grid or solar power since the last reading that was not enough,
    /// or was missing.
    enough_since_ms: Option<u64>,
    /// The first doubtful reading ([`DOUBT_MS`]) since the last enough grid power: the hold counts
    /// from it unless an enough one comes in time.
    doubt_since_ms: Option<u64>,
    /// The start of the hold that runs.
    hold_since_ms: Option<u64>,
}

impl Default for Solar {
    fn default() -> Self {
        Solar::new()
    }
}

impl Solar {
    /// The option off, the sun does not decide.
    pub const fn new() -> Solar {
        Solar {
            settings: Settings::DEFAULT,
            selected: false,
            phase: Phase::Off,
            reason: None,
            basis: Basis {
                reference: Reference::Grid,
                battery: Battery::None,
                accepted_w: 0,
                phases: 1,
            },
            voltage_mv: 0,
            cap_ma: 0,
            lowered_ms: None,
            low_ma: 0,
            lows: Window::EMPTY,
            input_lows: [InputLows::NOTHING; 2],
            enough_since_ms: None,
            doubt_since_ms: None,
            hold_since_ms: None,
        }
    }

    /// The installer's settings, a level: they act from the next evaluation.
    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
    }

    pub fn enabled(&self) -> bool {
        self.settings.enabled
    }

    /// Moves the cap to `t.now_ms`, after the shedder evaluated the inputs of this turn.
    pub fn evaluate(&mut self, t: &Turn, inputs: &GridInputs, ev: &EvCurrent) {
        self.selected = t.selected;
        if !t.selected || !self.settings.enabled {
            self.phase = Phase::Off;
            self.reason = None;
            self.wait(t.now_ms);
            return;
        }
        let basis = Basis {
            reference: self.settings.reference,
            battery: self.settings.battery,
            accepted_w: self.settings.accepted_w,
            phases: t.phases,
        };
        // Only Nova's own start or a charge that it asks for: a wake by anything else finds the
        // cap at 0, and nothing asked.
        let runs = t.asked_ma > 0 && t.charge != Charge::None;
        let entering = self.phase == Phase::Off || basis != self.basis;
        if entering {
            self.basis = basis;
            // Without a vehicle there is no charge to hold for the next one.
            self.enter(t, runs && t.charge != Charge::NoVehicle);
        } else if runs && self.cap_ma > 0 {
            self.phase = Phase::Following;
        } else if self.phase == Phase::Following {
            self.phase = Phase::Waiting;
            // Asked and proven, but not awake: a start whose time has passed. Every other end is a
            // pause, and the next start needs a steady surplus again.
            let proven_ma = self.steady_ma();
            if t.asked_ma == 0 || self.hold_since_ms.is_some() || proven_ma < MIN_CHARGE_MA {
                self.wait(t.now_ms);
            } else {
                self.cap_ma = self.cap_ma.min(proven_ma);
            }
        }

        let needed = self.needed(inputs);
        self.reason = not_live(&needed).map(|reason| {
            if needed.iter().flatten().all(|i| is_missing(i)) {
                shedder::Reason::NoSource
            } else {
                reason
            }
        });
        let live = self.reason.is_none();
        let fresh = live && needed.iter().flatten().any(|input| input.is_fresh());
        if fresh || entering {
            self.voltage_mv = t.voltage_mv;
        }
        let reading = live.then(|| self.reading(inputs));
        // The vehicle's current around the newest reading widens until the next one, so its target
        // may still fall.
        let low_ma = reading.map_or(0, |r| self.target_ma(r, r.low_ma));
        for (lows, input) in self.input_lows.iter_mut().zip(needed) {
            lows.take(low_ma, input);
        }
        // A slow topic says nothing while its last value is in force.
        for input in needed.iter().flatten().filter(|input| input.is_fresh()) {
            let arrived_ms = input.newest().map_or(t.now_ms, |r| r.received_at_ms);
            let until_ms = arrived_ms.min(t.now_ms).saturating_sub(1);
            self.push_low(until_ms, self.low_ma);
        }
        if fresh || low_ma < self.low_ma {
            self.push_low(t.now_ms, low_ma);
        }
        self.low_ma = low_ma;
        let steady_ma = self.steady_ma();

        let reading = reading.filter(|_| fresh || entering);
        if self.phase == Phase::Following {
            let before_ma = self.cap_ma;
            self.follow(t, reading, steady_ma, &needed, entering, ev);
            if self.cap_ma < before_ma {
                self.lowered_ms = Some(t.now_ms);
            }
        } else if !live {
            self.wait(t.now_ms);
        } else if reading.is_some() {
            // Nothing is drawn: the cap is what the car would start with, both ways.
            self.cap_ma = if steady_ma < MIN_CHARGE_MA {
                0
            } else {
                steady_ma
            };
        }
    }

    /// Mode Solar was chosen, or the targets are computed in another way. A hold that runs keeps
    /// its start, so settings saved again and again cannot prolong it (INV6).
    fn enter(&mut self, t: &Turn, runs: bool) {
        if !runs {
            self.phase = Phase::Waiting;
            self.wait(t.now_ms);
            return;
        }
        self.phase = Phase::Following;
        // Never above what the charge runs at: only a steady surplus raises it.
        self.cap_ma = whole_amperes(t.asked_ma).max(MIN_CHARGE_MA);
        self.enough_since_ms = None;
        self.restart_lows(t.now_ms);
    }

    /// No current until a steady surplus.
    fn wait(&mut self, now_ms: u64) {
        if self.phase == Phase::Following {
            self.phase = Phase::Waiting;
        }
        self.cap_ma = 0;
        self.enough_since_ms = None;
        self.doubt_since_ms = None;
        self.hold_since_ms = None;
        self.restart_lows(now_ms);
    }

    /// Nothing is proven.
    fn restart_lows(&mut self, now_ms: u64) {
        self.lows = Window::EMPTY;
        self.push_low(now_ms, 0);
        self.input_lows = [InputLows::NOTHING; 2];
    }

    fn push_low(&mut self, at_ms: u64, low_ma: u32) {
        self.lows.push(at_ms / BUCKET_MS, low_ma, u32::min);
    }

    /// One turn of a charge that runs or starts. `reading`: the one that this turn takes.
    fn follow(
        &mut self,
        t: &Turn,
        reading: Option<Reading>,
        steady_ma: u32,
        needed: &[Option<&GridInput>; 2],
        entering: bool,
        ev: &EvCurrent,
    ) {
        let live = self.reason.is_none();
        let mut buys = false;
        let mut proven = false;
        if let Some(mut r) = reading {
            let follows = |at_ms| t.now_ms.saturating_sub(at_ms) < FOLLOW_MS;
            let by_grid = self.basis.reference == Reference::Grid;
            if by_grid && self.lowered_ms.is_some_and(follows) {
                r.high_ma = r.high_ma.max(ev.latest_ma(t.now_ms).unwrap_or(0));
            }
            let high_ma = self.target_ma(r, r.high_ma);
            // With the grid, a car that draws less than it may does not lower the cap.
            let falls = match self.basis.reference {
                Reference::Grid => r.grid_milli > self.aim_milli(),
                Reference::SolarPower => true,
            };
            if falls || entering {
                let allowed_ma = whole_amperes(high_ma).max(MIN_CHARGE_MA);
                self.cap_ma = self.cap_ma.min(allowed_ma);
            }
            // A full car whose `$GG` is lost would keep its last current for ever: after a while,
            // only the export proves the sun.
            let proves_ma = if ev.is_older(t.now_ms, DOUBT_MS) {
                0
            } else {
                r.high_ma
            };
            let enough = self.target_ma(r, proves_ma) >= MIN_CHARGE_MA
                || self.nothing_bought(r, ev.is_silent(t.now_ms));
            // A reading from before the car drew, taken with its current since, tells that as sun.
            let lowest = Reading {
                high_ma: r.low_ma,
                ..r
            };
            proven = enough
                && (self.target_ma(r, r.low_ma) >= MIN_CHARGE_MA
                    || self.nothing_bought(lowest, ev.is_silent(t.now_ms)));
            if enough {
                // Only a new grid or solar power proves it. A new battery power is joined with an
                // old grid power, and with a vehicle current that has widened since.
                let first = needed[0].filter(|input| input.is_fresh());
                if let Some(power) = first.and_then(GridInput::newest) {
                    self.doubt_since_ms = None;
                    self.enough_since_ms.get_or_insert(power.received_at_ms);
                }
                let steady = |since_ms| {
                    let mut newest = needed.iter().flatten().filter_map(|input| input.newest());
                    newest.all(|r| r.received_at_ms.saturating_sub(since_ms) >= STEADY_MS)
                };
                if self.enough_since_ms.is_some_and(steady) {
                    self.hold_since_ms = None;
                }
            } else {
                buys = !self.buys_nothing(r);
                self.enough_since_ms = None;
                self.doubt_since_ms.get_or_insert(t.now_ms);
                self.cap_ma = MIN_CHARGE_MA;
            }
            self.cap_ma = self.cap_ma.max(steady_ma);
        } else if !live {
            self.enough_since_ms = None;
            self.doubt_since_ms.get_or_insert(t.now_ms);
        }
        // The owner wants a slot to end on time: no hold at the price of the peak.
        if t.handed_over && !proven {
            self.wait(t.now_ms);
            return;
        }
        let in_time = |since_ms| t.now_ms.saturating_sub(since_ms) < DOUBT_MS;
        let doubtful = live && !buys && self.doubt_since_ms.is_some_and(in_time);
        if !doubtful {
            if let Some(since_ms) = self.doubt_since_ms.take() {
                self.hold_since_ms.get_or_insert(since_ms);
            }
        }
        let Some(since_ms) = self.hold_since_ms else {
            return;
        };
        let left = t.now_ms.saturating_sub(since_ms) < self.hold_ms();
        // Nothing holds a controller that wakes while its pause is asked for: the start ends first.
        if left || t.charge == Charge::Starting {
            self.cap_ma = MIN_CHARGE_MA;
        } else {
            self.wait(t.now_ms);
        }
    }

    /// The highest current that every target allowed, over the last 60 s and since the reading
    /// before of each needed input.
    fn steady_ma(&self) -> u32 {
        let inputs = self.input_lows.iter().map(InputLows::min_ma);
        whole_amperes(self.lows.values().chain(inputs).fold(NO_LIMIT_MA, u32::min))
    }

    /// The needed inputs. The battery power is optional with battery first, but needed once it is
    /// configured (D2).
    fn needed<'a>(&self, inputs: &'a GridInputs) -> [Option<&'a GridInput>; 2] {
        let battery = Some(inputs.battery());
        match (self.basis.reference, self.basis.battery) {
            (Reference::SolarPower, _) => [Some(inputs.solar()), None],
            (Reference::Grid, Battery::None) => [Some(inputs.power()), None],
            (Reference::Grid, Battery::CarFirst) => [Some(inputs.power()), battery],
            (Reference::Grid, Battery::BatteryFirst) => {
                [Some(inputs.power()), battery.filter(|i| !is_missing(i))]
            }
        }
    }

    /// The newest needed readings, which are live.
    fn reading(&self, inputs: &GridInputs) -> Reading {
        let value = |input: &GridInput| {
            let reading = input.newest().filter(|_| !is_missing(input));
            reading.map_or(0, |r| r.value_milli)
        };
        let discharge = value(inputs.battery());
        match self.basis.reference {
            Reference::SolarPower => Reading {
                solar_milli: value(inputs.solar()).max(0),
                ..Reading::default()
            },
            Reference::Grid => {
                let ev = inputs.power().newest().map(|r| r.ev).unwrap_or_default();
                Reading {
                    // Each is at most 500,000 W: the sum fits.
                    grid_milli: value(inputs.power())
                        + match self.basis.battery {
                            Battery::None => 0,
                            Battery::CarFirst => discharge,
                            Battery::BatteryFirst => discharge.max(0),
                        },
                    solar_milli: 0,
                    low_ma: ev.low_ma,
                    high_ma: ev.high_ma,
                }
            }
        }
    }

    /// The current that the sun allows if the car drew `ev_ma` within this reading, raised to 6 A
    /// at most by the accepted grid power (D1).
    fn target_ma(&self, r: Reading, ev_ma: u32) -> u32 {
        let cap_ma = |bought_milli: i64| {
            let power_milli = i64::from(r.solar_milli) + i64::from(self.aim_milli()) + bought_milli;
            Limit::power(power_milli, self.voltage_mv, self.basis.phases)
                .cap_ma(r.grid_milli, ev_ma)
        };
        let filled_ma = cap_ma(self.accepted_milli()).min(MIN_CHARGE_MA);
        cap_ma(0).max(filled_ma)
    }

    /// The car draws, and buys no more than was accepted: 6 A is right whatever the target, which
    /// is then a measuring error. The current must be known.
    fn nothing_bought(&self, r: Reading, silent: bool) -> bool {
        self.buys_nothing(r) && r.high_ma >= DRAWING_MA && !silent
    }

    /// The home gives no more than was accepted for the car, from the grid nor from a battery that
    /// has its power measured. With battery first, the export that the battery leaves is there.
    fn buys_nothing(&self, r: Reading) -> bool {
        let bought_milli = i64::from(r.grid_milli) - i64::from(self.aim_milli());
        self.basis.reference == Reference::Grid && bought_milli <= self.accepted_milli()
    }

    /// The grid power to reach, negative for an export.
    fn aim_milli(&self) -> i32 {
        if self.battery_first() {
            -(BATTERY_FIRST_EXPORT_W as i32 * 1000)
        } else {
            0
        }
    }

    fn accepted_milli(&self) -> i64 {
        // It asks for the opposite of the export that battery first needs.
        if self.battery_first() {
            0
        } else {
            i64::from(self.basis.accepted_w) * 1000
        }
    }

    fn battery_first(&self) -> bool {
        self.basis.reference == Reference::Grid && self.basis.battery == Battery::BatteryFirst
    }

    fn hold_ms(&self) -> u64 {
        u64::from(self.settings.hold_s) * 1000
    }

    /// When the hold that runs ends.
    pub fn hold_until_ms(&self) -> Option<u64> {
        self.hold_since_ms
            .map(|since_ms| since_ms.saturating_add(self.hold_ms()))
    }

    /// When the cap may fall without a new reading.
    pub fn next_fall_ms(&self) -> Option<u64> {
        let doubt_until_ms = self.doubt_since_ms.map(|at| at.saturating_add(DOUBT_MS));
        doubt_until_ms.into_iter().chain(self.hold_until_ms()).min()
    }

    /// The cap for the resolver.
    pub fn cap(&self) -> CapState {
        let value_ma = self.cap_ma;
        match (self.selected, self.reason) {
            (false, _) => CapState::Absent,
            (true, Some(_)) => CapState::Stale { value_ma },
            (true, None) => CapState::Fresh { value_ma },
        }
    }

    pub fn status(&self, inputs: &GridInputs) -> SolarStatus {
        let enabled = self.settings.enabled;
        let live_w = |input: &GridInput| {
            let live = enabled && input.status() == InputStatus::Live;
            let reading = input.newest().filter(|_| live)?;
            Some(reading.value_milli / 1000)
        };
        SolarStatus {
            enabled,
            state: match (self.phase, self.reason) {
                (Phase::Off, _) if self.selected => State::NoData(Reason::OptionOff),
                (Phase::Off, _) => State::Off,
                (_, Some(reason)) => State::NoData(Reason::Input(reason)),
                (Phase::Waiting, None) => State::Waiting,
                (Phase::Following, None) if self.hold_since_ms.is_some() => State::Holding,
                (Phase::Following, None) => State::Following,
            },
            hold_until_ms: self.hold_until_ms(),
            grid_power_w: live_w(inputs.power()),
            battery_power_w: live_w(inputs.battery()),
            solar_power_w: live_w(inputs.solar()),
        }
    }
}

/// The lowest targets around the last two readings of one needed input.
#[derive(Clone, Copy, Debug)]
struct InputLows {
    /// Since its newest reading.
    newest_ma: u32,
    /// Between the reading before and that one.
    before_ma: u32,
}

impl InputLows {
    const NOTHING: InputLows = InputLows {
        newest_ma: 0,
        before_ma: 0,
    };

    /// The target of this turn. An input that is not needed limits nothing.
    fn take(&mut self, low_ma: u32, input: Option<&GridInput>) {
        *self = match input {
            None => InputLows {
                newest_ma: NO_LIMIT_MA,
                before_ma: NO_LIMIT_MA,
            },
            Some(input) if input.is_fresh() => InputLows {
                newest_ma: low_ma,
                before_ma: self.newest_ma,
            },
            Some(_) => InputLows {
                newest_ma: self.newest_ma.min(low_ma),
                ..*self
            },
        };
    }

    fn min_ma(&self) -> u32 {
        self.newest_ma.min(self.before_ma)
    }
}

/// The newest needed readings, joined.
#[derive(Clone, Copy, Debug, Default)]
struct Reading {
    /// The grid power corrected for the battery, mW; 0 with the other reference.
    grid_milli: i32,
    /// The solar power for the car, mW; 0 with the other reference.
    solar_milli: i32,
    /// The vehicle's current around the grid reading.
    low_ma: u32,
    high_ma: u32,
}

fn is_missing(input: &GridInput) -> bool {
    input.status() == InputStatus::Missing
}

fn whole_amperes(ma: u32) -> u32 {
    ma / 1000 * 1000
}
