#!/usr/bin/env bash
# Task 2.4, after rebase. Run from the repository root with the pre-change ref.
# Use the same controller, clock, random inputs and test harness for both builds.
set -euo pipefail
base=${1:-main}
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
git archive "$base" Cargo.toml Cargo.lock crates tools/nova-nvs | tar -x -C "$tmp"
cat > "$tmp/crates/evse-core/tests/wake_baseline.rs" <<'RS'
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::week::{at, night};
use charger_support::ChargerHarness;
use evse_core::charger::{Command, Mode};
use link_support::FakeController;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use std::io::{BufWriter, Write};

#[test]
fn frames() {
    let output = std::fs::File::create(std::env::var_os("WAKE_TRACE").unwrap()).unwrap();
    let mut trace = BufWriter::new(output);
    let mut rng = TestRunner::deterministic();
    let steps = prop::collection::vec((0..14u8, 6..=32u32, 1..90_000u64), 8..32);
    for case in 0..Config::default().cases {
        use proptest::strategy::ValueTree;
        let mut ctl = FakeController::idle_v9();
        ctl.at_events = true;
        ctl.ev_flag = true;
        let mut h = ChargerHarness::started(ctl, 16_000);
        h.set_schedule(night());
        h.set_wall_clock(at(0, 21, 0));
        if case % 2 == 1 {
            h.set_access(true, true);
        }
        for (op, amps, ms) in steps.new_tree(&mut rng).unwrap().current() {
            let cmd = match op {
                0 => Command::Pause,
                1 => Command::Resume,
                2 => Command::SetMode(Mode::Off),
                3 => Command::SetMode(Mode::Normal),
                4..=6 => {
                    h.ctl.awake_state = op - 3;
                    if matches!(h.ctl.state, 1..=3) {
                        h.ctl.state = h.ctl.awake_state;
                    }
                    h.advance(ms);
                    continue;
                }
                8 | 9 => Command::SetMode(Mode::Scheduled),
                10 => Command::Boost { duration_s: None },
                11 | 12 => {
                    if case % 2 == 1 {
                        h.tap(0);
                    }
                    h.advance(ms);
                    continue;
                }
                13 => {
                    if matches!(h.ctl.state, 1..=3) {
                        let bytes = h.ctl.enter_fault(h.now, 0x06);
                        h.receive(&bytes);
                        h.advance(2_000);
                        let bytes = h.ctl.recover(h.now);
                        h.receive(&bytes);
                    }
                    h.advance(ms);
                    continue;
                }
                _ => Command::SetPermanentLimit { limit_ma: amps * 1000 },
            };
            // Choosing Scheduled ends a user pause since this change, by decision: end it first in both
            // builds, or leave the mode where a Resume is refused.
            if cmd == Command::SetMode(Mode::Scheduled)
                && h.ch.settings().mode == Mode::Normal
                && h.command(Command::Resume).is_err()
            {
                h.advance(ms);
                continue;
            }
            let _ = h.command(cmd);
            h.advance(ms);
        }
        for f in h.sent {
            writeln!(trace, "{case} {} {}", f.at_ms, f.body).unwrap();
        }
    }
    trace.flush().unwrap();
}
RS

trace() {
    WAKE_TRACE="$tmp/$1" CARGO_TARGET_DIR="$tmp/target" cargo test --locked \
        --manifest-path "$tmp/Cargo.toml" -p evse-core --test wake_baseline
}
trace before
for crate in rapi evse-core; do
    cp -R "crates/$crate/src/." "$tmp/crates/$crate/src/"
done
trace after
diff -u "$tmp/before" "$tmp/after"
