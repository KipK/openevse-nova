//! Change `m1-debug-console` task 2.4: the existing `rapi-link` scenario tests, re-run with a
//! console read pending throughout. Each file is included as is; its `link_support` harness
//! sees it is compiled into this binary ([`link_support::flood_binary`]) and keeps one
//! console `$G3` read pending, re-submitted as soon as one ends, on top of every harness
//! invariant plus the console ones. L1.
// Each included file declares its own `link_support`, as in its own binary.
#![allow(clippy::duplicate_mod)]
#[path = "link.rs"]
mod link;
#[path = "link_control.rs"]
mod link_control;
#[path = "link_invariants.rs"]
mod link_invariants;
#[path = "link_start.rs"]
mod link_start;
mod link_support;

use link_support::{FakeController, Harness};
use rapi::link::{Start, TargetKind};

/// Not vacuous: the included scenarios really run with console reads on the wire, about one
/// per exchange plus the 1000 ms gap while the link is idle.
#[test]
fn console_reads_are_sent_during_the_flood() {
    let mut h = Harness::started(
        FakeController::charging_v9(),
        Some(TargetKind::Run {
            current_a: 16,
            start: Start::Unlock,
        }),
    );
    h.advance(60_000);
    let reads = h.console_bodies().iter().filter(|b| **b == "G3").count();
    assert!(reads >= 30, "{reads} console reads in 60 s");
}
