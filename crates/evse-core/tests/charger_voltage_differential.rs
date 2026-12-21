//! Invariant G4 of change `m2-grid-voltage` (task 1.6b): for any sequence of voltage
//! readings, the `$SC`, `$FS`, `$FE` and `$SB` frames the charger emits are the same, in
//! order, as with no reading, against a controller model that answers each frame at once.
//! The voltage may only change `$SV` and the energy figures, never what is asked of the relay
//! or the current. L1, 10 000 cases.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{config, normal, ChargerHarness};
use evse_core::charger::{Command, Mode};
use evse_core::measurement::{PayloadError, RawReading};
use link_support::FakeController;
use proptest::prelude::*;

#[derive(Clone, Debug)]
enum Op {
    Advance(u16),
    Permanent(u32),
    InstallerMax(u32),
    Off(bool),
    Pause,
    Resume,
    Unplug(bool),
    /// A new message in the cell; the cell keeps it until the next one.
    Live(i32),
    Retained(i32),
    Error(u8),
    Cleared,
    /// The MQTT settings changed.
    Rev,
}

fn op() -> impl Strategy<Value = Op> {
    // Millivolts from far below to far above the accepted 80000..=480000 range.
    let mv = prop_oneof![
        80_000i32..=480_000,
        230_000i32..=240_000,
        Just(79_999),
        Just(480_001),
        Just(i32::MIN),
        Just(i32::MAX),
    ];
    prop_oneof![
        4 => (1u16..8000).prop_map(Op::Advance),
        1 => (6000u32..=32_000).prop_map(Op::Permanent),
        1 => (0u32..=40_000).prop_map(Op::InstallerMax),
        1 => any::<bool>().prop_map(Op::Off),
        1 => Just(Op::Pause),
        1 => Just(Op::Resume),
        1 => any::<bool>().prop_map(Op::Unplug),
        3 => mv.clone().prop_map(Op::Live),
        1 => mv.prop_map(Op::Retained),
        1 => (0u8..3).prop_map(Op::Error),
        1 => Just(Op::Cleared),
        1 => Just(Op::Rev),
    ]
}

/// The MQTT cell as core 1 sees it at each turn.
#[derive(Default)]
struct Cell {
    rev: u32,
    reading: Option<RawReading>,
}

/// Core 1's control frames, in order: `$SC`, `$FS`, `$FE`, `$SB` (bodies as sent).
fn control_frames(h: &ChargerHarness) -> Vec<String> {
    h.sent
        .iter()
        .map(|s| s.body.as_str())
        .filter(|b| ["SC", "FS", "FE", "SB"].iter().any(|p| b.starts_with(p)))
        .map(str::to_owned)
        .collect()
}

fn harness() -> ChargerHarness {
    let mut h = ChargerHarness::new(config(), normal(16_000), FakeController::charging_v9());
    h.start();
    h.advance(5000);
    h
}

fn run(ops: &[Op], with_voltage: bool) -> Vec<String> {
    let mut h = harness();
    let mut cell = Cell::default();
    for op in ops {
        let at = h.now;
        match op {
            Op::Advance(ms) => h.advance(u64::from(*ms)),
            Op::Permanent(ma) => {
                let _ = h.command(Command::SetPermanentLimit { limit_ma: *ma });
            }
            Op::InstallerMax(ma) => h.set_installer_max(*ma),
            Op::Off(off) => {
                let _ = h.command(Command::SetMode(if *off {
                    Mode::Off
                } else {
                    Mode::Normal
                }));
            }
            Op::Pause => {
                let _ = h.command(Command::Pause);
            }
            Op::Resume => {
                let _ = h.command(Command::Resume);
            }
            Op::Unplug(unplugged) => {
                h.ctl.state = if *unplugged { 0x01 } else { 0x03 };
                h.ctl.awake_state = h.ctl.state;
                let line = h.ctl.at_line();
                h.inject(&line);
            }
            Op::Live(mv) => cell.reading = Some(RawReading::live(Ok(*mv), at)),
            Op::Retained(mv) => cell.reading = Some(RawReading::retained(Ok(*mv), at)),
            Op::Error(k) => {
                let e = [
                    PayloadError::TooLong,
                    PayloadError::NotANumber,
                    PayloadError::OutOfRange,
                ][usize::from(*k)];
                cell.reading = Some(RawReading::live(Err(e), at));
            }
            Op::Cleared => cell.reading = None,
            Op::Rev => cell.rev += 1,
        }
        // The control turn reads the cell before it acts (D2).
        if with_voltage {
            h.ch.observe_grid_voltage(cell.rev, cell.reading);
        }
        h.advance(1);
    }
    h.advance(10_000);
    control_frames(&h)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    #[test]
    fn voltage_readings_never_change_the_control_frames(
        ops in proptest::collection::vec(op(), 1..40),
    ) {
        let with = run(&ops, true);
        let without = run(&ops, false);
        prop_assert_eq!(with, without);
    }
}

/// The property above is not vacuous: a live reading does reach the controller as `$SV`.
#[test]
fn a_live_reading_is_sent_to_the_controller() {
    let mut h = harness();
    h.ch.observe_grid_voltage(0, Some(RawReading::live(Ok(236_400), h.now)));
    h.advance(60_000);
    assert!(
        h.sent.iter().any(|s| s.body == "SV 236400"),
        "{:?}",
        h.sent.iter().map(|s| s.body.as_str()).collect::<Vec<_>>()
    );
}
