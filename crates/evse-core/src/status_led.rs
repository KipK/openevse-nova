//! What the colour LEDs of the Wi-Fi board show (change `m4-status-led`, design D2 to D5): a
//! colour, an effect and a brightness from the published state, the network, the settings, "wake"
//! and the time. The time is given, never read. The firmware only renders.
//!
//! A recovery stage of the board button replaces the effect of the network (change
//! `m4-physical-recovery`, design D4).

use crate::board_button::Stage;
use crate::charger::ChargeStatus;

/// How often the light is updated; [`Effect::lit`] counts these.
pub const TICK_MS: u64 = 250;
/// A published state older than this says nothing of the charger (`api` asserts that it is its own
/// bound).
pub const STATE_MAX_AGE_MS: u64 = 1_000;
pub const MAX_BRIGHTNESS_PCT: u8 = 100;
/// A fault is never dimmer than this.
pub const FAULT_MIN_BRIGHTNESS_PCT: u8 = 10;
pub const REST_DELAY_MIN_S: u16 = 10;
pub const REST_DELAY_MAX_S: u16 = 3_600;

/// What the installer chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub brightness_pct: u8,
    /// Never above `brightness_pct` in effect: the lower of the two applies.
    pub rest_brightness_pct: u8,
    /// Time without a change before the light rests.
    pub rest_delay_s: u16,
}

impl Settings {
    pub const DEFAULT: Settings = Settings {
        brightness_pct: 40,
        rest_brightness_pct: 5,
        rest_delay_s: 60,
    };
}

impl Default for Settings {
    fn default() -> Settings {
        Settings::DEFAULT
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    White,
    Red,
    Green,
    Yellow,
    Teal,
    Violet,
}

impl Colour {
    /// Red, green and blue at full brightness.
    pub const fn rgb(self) -> [u8; 3] {
        match self {
            Colour::White => [255, 255, 255],
            Colour::Red => [255, 0, 0],
            Colour::Green => [0, 255, 0],
            Colour::Yellow => [255, 180, 0],
            Colour::Teal => [0, 255, 160],
            Colour::Violet => [160, 0, 255],
        }
    }
}

/// The colour of a charger state. `controller_fault` is the closed gate of that name, which a
/// failed self-test closes without the status `fault`.
pub const fn colour(status: ChargeStatus, controller_fault: bool) -> Colour {
    match status {
        ChargeStatus::Unknown => Colour::White,
        ChargeStatus::Fault { .. } => Colour::Red,
        _ if controller_fault => Colour::Red,
        ChargeStatus::Disconnected => Colour::Green,
        ChargeStatus::Connected => Colour::Yellow,
        ChargeStatus::Charging => Colour::Teal,
        ChargeStatus::Paused { .. } | ChargeStatus::Disabled => Colour::Violet,
    }
}

/// `rgb` at `pct` percent; above 100 is 100.
pub const fn dim(rgb: [u8; 3], pct: u8) -> [u8; 3] {
    let pct = if pct > MAX_BRIGHTNESS_PCT {
        MAX_BRIGHTNESS_PCT
    } else {
        pct
    };
    // At most 255 * 100 / 100.
    const fn part(value: u8, pct: u8) -> u8 {
        (value as u16 * pct as u16 / 100) as u8
    }
    [part(rgb[0], pct), part(rgb[1], pct), part(rgb[2], pct)]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    /// The home network is connected.
    Connected,
    /// It is not, and Nova's access point is up.
    AccessPoint,
    /// Neither.
    Joining,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Steady,
    /// 1 s on, 1 s off.
    SlowBlink,
    /// 250 ms each.
    FastBlink,
    /// One, two or three flashes of 250 ms in 2 s, by the stage.
    Recovery(Stage),
}

impl Effect {
    /// Whether the light is on during tick `tick`, a count of [`TICK_MS`].
    pub const fn lit(self, tick: u32) -> bool {
        match self {
            Effect::Steady => true,
            Effect::SlowBlink => tick & 4 == 0,
            Effect::FastBlink => tick & 1 == 0,
            Effect::Recovery(stage) => tick & 1 == 0 && tick & 7 <= 2 * stage as u32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inputs {
    pub status: ChargeStatus,
    /// The gate `controller_fault` is closed.
    pub controller_fault: bool,
    /// Whether a vehicle is plugged in, `None` when unknown.
    pub vehicle: Option<bool>,
    /// Age of the published state that the three fields above come from.
    pub state_age_ms: u64,
    pub network: Network,
    pub settings: Settings,
    /// Since the last update: a press of the front button, a new warning, or a badge presented
    /// while one is required (once for a badge held there).
    pub wake: bool,
    /// The stage of the board button; a wake for as long as it lasts.
    pub recovery: Option<Stage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    pub colour: Colour,
    pub effect: Effect,
    pub brightness_pct: u8,
    /// The delay before rest has passed without a change; never in a fault.
    pub at_rest: bool,
    /// Ticks since the recovery stage began, in its cycle of 8: the flashes count from here. 0
    /// without one.
    pub recovery_tick: u8,
}

impl Output {
    /// What every LED shows during tick `tick`.
    pub const fn rgb(self, tick: u32) -> [u8; 3] {
        let tick = match self.effect {
            Effect::Recovery(_) => self.recovery_tick as u32,
            _ => tick,
        };
        if self.effect.lit(tick) {
            dim(self.colour.rgb(), self.brightness_pct)
        } else {
            [0, 0, 0]
        }
    }
}

/// The memory that rest needs.
#[derive(Clone, Copy, Debug, Default)]
pub struct StatusLed {
    /// The colour and the settings of the last update.
    last: Option<(Colour, Settings)>,
    /// The last known presence of a vehicle.
    vehicle: Option<bool>,
    /// When the delay before rest started.
    since_ms: u64,
    /// The recovery stage of the last update, and the updates since it began, modulo 8.
    recovery: Option<Stage>,
    recovery_tick: u8,
}

impl StatusLed {
    pub const fn new() -> StatusLed {
        StatusLed {
            last: None,
            vehicle: None,
            since_ms: 0,
            recovery: None,
            recovery_tick: 0,
        }
    }

    /// `now_ms` is a monotonic time. Called once every [`TICK_MS`].
    pub fn update(&mut self, now_ms: u64, inputs: &Inputs) -> Output {
        let stale = inputs.state_age_ms > STATE_MAX_AGE_MS;
        let colour = if stale {
            Colour::White
        } else {
            colour(inputs.status, inputs.controller_fault)
        };
        // An unknown presence between two equal ones is no move of the plug.
        let vehicle = inputs.vehicle.filter(|_| !stale).or(self.vehicle);
        let plug_moved = self.vehicle.is_some() && vehicle != self.vehicle;
        self.vehicle = vehicle;
        let settings = inputs.settings;
        let fault = colour == Colour::Red;
        // Not the network, and not the blinking: a lost network must not light up all night.
        if inputs.wake
            || inputs.recovery.is_some()
            || fault
            || plug_moved
            || self.last != Some((colour, settings))
        {
            self.since_ms = now_ms;
        }
        self.last = Some((colour, settings));
        // Counted in updates, not in time: a late tick must not swallow a flash.
        self.recovery_tick = if inputs.recovery.is_some() && inputs.recovery == self.recovery {
            self.recovery_tick.wrapping_add(1) % 8
        } else {
            0
        };
        self.recovery = inputs.recovery;

        let effect = match (inputs.recovery, inputs.network) {
            _ if fault => Effect::Steady,
            (Some(stage), _) => Effect::Recovery(stage),
            (None, Network::Connected) => Effect::Steady,
            (None, Network::AccessPoint) => Effect::SlowBlink,
            (None, Network::Joining) => Effect::FastBlink,
        };
        let normal = settings.brightness_pct.min(MAX_BRIGHTNESS_PCT);
        let quiet_ms = now_ms.saturating_sub(self.since_ms);
        let at_rest = !fault && quiet_ms >= u64::from(settings.rest_delay_s) * 1_000;
        let brightness_pct = if fault {
            normal.max(FAULT_MIN_BRIGHTNESS_PCT)
        } else if at_rest {
            normal.min(settings.rest_brightness_pct)
        } else {
            normal
        };
        Output {
            colour,
            effect,
            brightness_pct,
            at_rest,
            recovery_tick: self.recovery_tick,
        }
    }
}
