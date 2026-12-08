//! Nova charging domain, independent of the controller transport.
//!
//! [`constraints`] decides the permitted current and whether charging may run, from every
//! current cap (min-combined) and permission gate (AND-ed). It does not depend on `rapi`: the
//! firmware glue maps the link snapshot to [`constraints::Inputs`] and the resulting
//! [`constraints::ControllerTarget`] back to a link target (design D1).
#![no_std]
#![forbid(unsafe_code)]

pub mod constraints;
