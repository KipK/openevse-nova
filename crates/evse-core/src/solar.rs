//! Solar charging (change `m2-solar-divert`). Pure, no transport. The refresh delay of the
//! readings is shared with load shedding and lives in [`crate::shedding::Settings`].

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
