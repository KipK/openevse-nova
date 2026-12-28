//! Change `m4-controller-display` task 1.1: the existing `rapi-link` scenario tests, re-run with a
//! display whose text and colour change on every turn. Each file is included as is, times of the
//! frames included: a display command that delays, starves or replaces any other frame fails them.
//! The harness also checks that no other frame was due when one left, and the rules of
//! `link_support::display`. L1.
// Each included file declares its own `link_support`, as in its own binary.
#![allow(clippy::duplicate_mod)]
#[path = "link.rs"]
mod link;
#[path = "link_console.rs"]
mod link_console;
#[path = "link_control.rs"]
mod link_control;
#[path = "link_energy.rs"]
mod link_energy;
#[path = "link_health.rs"]
mod link_health;
#[path = "link_pause_unlock.rs"]
mod link_pause_unlock;
#[path = "link_start.rs"]
mod link_start;
mod link_support;
#[path = "link_voltage.rs"]
mod link_voltage;

use link_support::{FakeController, Harness};

/// Not vacuous: display commands really leave during the included scenarios, one every 250 ms.
#[test]
fn display_commands_are_sent_during_the_flood() {
    let mut h = Harness::started(FakeController::charging_v9(), None);
    h.advance(60_000);
    assert!(h.display.sent.len() >= 230, "{}", h.display.sent.len());
}
