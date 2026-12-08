//! Nova charging domain.
//!
//! [`constraints`] decides the permitted current and whether charging may run, from every
//! current cap (min-combined) and permission gate (AND-ed). It stays transport-free: it
//! does not depend on `rapi`, so other transports (OCPP profiles) enter as one more cap.
//!
//! [`charger`] owns the RAPI link and maps its snapshot to [`constraints::Inputs`] and the
//! resolution back to a link target (change `m1-charge-control`, design D1, which amends
//! the earlier D1: only `charger` imports `rapi`).
#![no_std]
// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(forbid(unsafe_code))))]

pub mod charger;
pub mod constraints;
