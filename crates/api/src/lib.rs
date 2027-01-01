//! Nova local API v1 as pure functions between an HTTP server and the domain
//! (OpenSpec change `m1-api-v1`, design D1). No server binding, no allocator.
// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(deny(unsafe_code))))]
#![no_std]

#[cfg(test)]
extern crate std;

#[macro_use]
mod names;

pub mod auth;
pub mod captive;
pub mod command;
pub mod console;
pub mod controller;
pub mod dto;
pub mod energy;
pub mod error;
pub mod firmware_update;
pub mod guard;
pub mod handover;
pub mod history;
pub mod input_report;
pub mod input_token;
pub mod installer;
pub mod installer_auth;
mod json;
pub mod languages;
pub mod lockout;
pub mod mdns;
pub mod mqtt;
pub mod pin;
pub mod queue;
pub mod render;
pub mod reset;
pub mod revision;
pub mod rfid;
pub mod route;
pub mod schedule;
pub mod session;
pub mod state;
pub mod supervision;
pub mod ui;
pub mod validity;
pub mod wifi_join;
pub mod wifi_scan;
pub mod write_bound;
pub mod ws;
