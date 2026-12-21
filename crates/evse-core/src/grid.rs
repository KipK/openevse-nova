//! The effective grid voltage (change `m2-grid-voltage`, design D1).
//!
//! A pure selector: the last usable live voltage reading since boot and since the last change
//! of the MQTT settings, else the configured nominal voltage. Time is not read here; the
//! receive time comes with the reading.
//!
//! Readings are only consumed here. Building one (`RawReading::live`, `::retained`,
//! `::with_time_floor`) belongs to the MQTT hand-off (structural test, task 2.2).

use crate::measurement::{RawReading, Received};
use rapi::link::{MAX_VOLTAGE_MV, MIN_VOLTAGE_MV};

/// Where the effective voltage comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoltageSource {
    /// A live reading, received at this monotonic time.
    Measured { received_at_ms: u64 },
    /// The configured nominal voltage.
    Nominal,
}

/// The voltage the meter and the controller use, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectiveVoltage {
    pub value_mv: u32,
    pub source: VoltageSource,
}

/// Remembers the newest usable live voltage reading of the current settings rev.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VoltageSelector {
    rev: u32,
    accepted: Option<(u32, u64)>,
}

impl VoltageSelector {
    pub const fn new() -> Self {
        VoltageSelector {
            rev: 0,
            accepted: None,
        }
    }

    /// Takes the latest voltage reading of this control turn and the MQTT settings rev.
    ///
    /// A rev that differs from the last one drops the accepted reading first (S4), then the
    /// reading is accepted only when it is live, a number and within the controller's `$SV`
    /// range. A retained replay, a payload error or an out-of-range value change nothing.
    pub fn observe(&mut self, rev: u32, reading: Option<RawReading>) {
        if rev != self.rev {
            self.rev = rev;
            self.accepted = None;
        }
        let Some(reading) = reading else { return };
        let Received::Live { at_ms } = reading.received() else {
            return;
        };
        let Ok(milli) = reading.value_milli() else {
            return;
        };
        // For a voltage the thousandths are millivolts.
        let Ok(value_mv) = u32::try_from(milli) else {
            return;
        };
        if !(MIN_VOLTAGE_MV..=MAX_VOLTAGE_MV).contains(&value_mv) {
            return;
        }
        // Spec: "until a newer usable reading replaces it", so an older one never does.
        // The same live message is seen again at each turn: keep the first receive time.
        // A different message, even of equal value, is newer.
        if let Some((_, prev_at)) = self.accepted {
            if at_ms < prev_at {
                return;
            }
        }
        self.accepted = Some((value_mv, at_ms));
    }

    /// The accepted reading, or `nominal_mv` when there is none. No age limit (owner).
    pub fn effective(&self, nominal_mv: u32) -> EffectiveVoltage {
        match self.accepted {
            Some((value_mv, received_at_ms)) => EffectiveVoltage {
                value_mv,
                source: VoltageSource::Measured { received_at_ms },
            },
            None => EffectiveVoltage {
                value_mv: nominal_mv,
                source: VoltageSource::Nominal,
            },
        }
    }
}
