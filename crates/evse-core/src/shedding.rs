//! Load shedding (change `m2-load-shedding`, design D8). Pure, no transport.
//!
//! [`inputs`] follows the grid readings (D2), [`ev_current`] the vehicle's own current (D4.1),
//! [`shedder`] turns both into the `LoadShedding` cap (D3 to D6). `overrun` follows the optional
//! "limit exceeded" signal, which only lowers that cap (change `m5-overrun-signal`).

pub mod ev_current;
pub mod inputs;
mod overrun;
pub mod shedder;
pub(crate) mod window;

/// What the cap falls back to when a needed input is not live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// Pause.
    Stop,
    /// At most the J1772 minimum.
    Min,
}

/// The installer's shedding settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    /// Total grid power limit, W; 0 = none.
    pub power_limit_w: u32,
    /// Current limit per phase, mA; 0 = none.
    pub current_limit_ma: u32,
    pub refresh_delay_s: u16,
    pub fallback: Fallback,
    /// 0 = off.
    pub rise_filter_s: u16,
}

impl Settings {
    /// Never set: no record, or one from before shedding. The delays are the defaults.
    pub const DISABLED: Settings = Settings {
        enabled: false,
        power_limit_w: 0,
        current_limit_ma: 0,
        refresh_delay_s: 90,
        fallback: Fallback::Stop,
        rise_filter_s: 60,
    };

    /// Settings lost (unreadable installer record): enabled with no limit, so shedding is
    /// never dropped silently. Validation refuses this in a PUT.
    pub const UNREADABLE: Settings = Settings {
        enabled: true,
        ..Settings::DISABLED
    };
}
