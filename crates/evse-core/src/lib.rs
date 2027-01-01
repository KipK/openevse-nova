//! Nova charging domain.
//!
//! [`board_button`] is the gesture on the button of the Wi-Fi board (change
//! `m4-physical-recovery`).
//!
//! [`constraints`] decides the permitted current and whether charging may run, from every
//! current cap (min-combined) and permission gate (AND-ed). It stays transport-free: it
//! does not depend on `rapi`, so other transports (OCPP profiles) enter as one more cap.
//!
//! [`charger`] owns the RAPI link and maps its snapshot to [`constraints::Inputs`] and the
//! resolution back to a link target (change `m1-charge-control`, design D1, which amends
//! the earlier D1: only `charger` imports `rapi`).
//!
//! [`energy`] is core 0's meter: it turns the counters the charger publishes into the total
//! and session energy (change `m2-phases-energy-meter`, design D1).
//!
//! [`grid`] picks the effective grid voltage: the last usable live reading, else the nominal one
//! (change `m2-grid-voltage`, design D1).
//!
//! [`language`] is the codes of the page's language packs (change `m6-language-packs`).
//!
//! [`shedding`] holds the load shedding settings (change `m2-load-shedding`).
//!
//! [`solar`] sizes the charge on spare solar power (change `m2-solar-divert`).
//!
//! [`measurement`] holds the raw readings that MQTT hands to the meter input (change
//! `m2-mqtt-client`, design D4).
//!
//! [`schedule`] turns UTC into local time and judges the weekly slots (change `m2-schedule-boost`).
//!
//! [`screen`] is what Nova writes on the controller's display (change `m4-controller-display`).
//!
//! [`status_led`] is what the colour LEDs of the Wi-Fi board show (change `m4-status-led`).
// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(forbid(unsafe_code))))]
#![no_std]

pub mod board_button;
pub mod charger;
pub mod constraints;
pub mod energy;
pub mod grid;
pub mod language;
pub mod measurement;
pub mod schedule;
pub mod screen;
pub mod shedding;
pub mod solar;
pub mod status_led;
