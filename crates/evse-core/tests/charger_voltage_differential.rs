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
    /// The controller reboots and reports it with `$AB`.
    Boot,
    /// The controller reboots and the `$AB` is lost.
    LostReboot,
    /// A service-level change on the controller: its voltage and capacity go back to defaults.
    ServiceLevel,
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
        Just(120_000),
        Just(230_000),
        Just(240_000),
        Just(480_001),
        Just(i32::MIN),
        Just(i32::MAX),
    ];
    prop_oneof![
        6 => (1u16..30_000).prop_map(Op::Advance),
        1 => (6000u32..=32_000).prop_map(Op::Permanent),
        1 => (0u32..=40_000).prop_map(Op::InstallerMax),
        1 => any::<bool>().prop_map(Op::Off),
        1 => Just(Op::Pause),
        1 => Just(Op::Resume),
        1 => any::<bool>().prop_map(Op::Unplug),
        1 => Just(Op::Boot),
        1 => Just(Op::LostReboot),
        1 => Just(Op::ServiceLevel),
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
fn control_frames(h: &ChargerHarness) -> Vec<(u64, String)> {
    h.sent
        .iter()
        .filter(|s| {
            ["SC", "FS", "FE", "SB"]
                .iter()
                .any(|p| s.body.starts_with(p))
        })
        .map(|s| (s.at_ms, s.body.clone()))
        .collect()
}

fn harness() -> ChargerHarness {
    // The controller reports its own state changes (`$AT`), as the real one does and as in the
    // other charger properties: without them Nova learns of a relay closure up to 5 s late, and
    // the harness's minimum off time oracle, which knows the closure itself, rejects the run.
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = ChargerHarness::new(config(), normal(16_000), ctl);
    h.start();
    h.advance(65_000);
    h
}

fn run(ops: &[Op], with_voltage: bool) -> ChargerHarness {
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
                // A controller that sleeps sleeps on.
                h.ctl.awake_state = if *unplugged { 0x01 } else { 0x03 };
                if matches!(h.ctl.state, 0x01..=0x03) {
                    h.ctl.state = h.ctl.awake_state;
                }
                let line = h.ctl.at_line();
                h.inject(&line);
            }
            Op::Boot => {
                let bytes = h.ctl.boot(h.now, false);
                h.inject(&bytes);
            }
            Op::LostReboot => {
                let state = h.ctl.state;
                let _ = h.ctl.reboot(h.now, state);
            }
            Op::ServiceLevel => h.ctl.change_service_level(),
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
            h.observe_voltage(cell.rev, cell.reading);
        }
        h.advance(1);
    }
    h.advance(10_000);
    h
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    #[test]
    fn voltage_readings_never_change_the_control_frames(
        ops in proptest::collection::vec(op(), 1..40),
    ) {
        let with = control_frames(&run(&ops, true));
        let without = control_frames(&run(&ops, false));
        prop_assert_eq!(with, without);
    }
}

/// The property above is not vacuous: a live reading does reach the controller as `$SV`.
#[test]
fn a_live_reading_is_sent_to_the_controller() {
    let mut h = harness();
    h.observe_voltage(0, Some(RawReading::live(Ok(236_400), h.now)));
    h.advance(60_000);
    assert!(
        h.sent.iter().any(|s| s.body == "SV 236400"),
        "{:?}",
        h.sent.iter().map(|s| s.body.as_str()).collect::<Vec<_>>()
    );
}

/// Coverage, so that the property above cannot pass vacuously: one fixed sequence in which
/// `$SB`, `$FE` and a synced `$SV` all occur, and the control frames still match.
#[test]
fn the_fixed_case_exercises_sb_fe_and_a_synced_sv() {
    let ops = [
        Op::Live(236_400),
        Op::Advance(40_000),
        Op::Pause,
        Op::Advance(29_000),
        Op::Advance(29_000),
        Op::Advance(12_000),
        Op::Live(241_000),
        Op::Resume,
        Op::Advance(30_000),
        Op::Boot,
        Op::Advance(20_000),
        Op::Live(230_500),
        Op::Advance(40_000),
    ];
    let with = run(&ops, true);
    let has = |h: &ChargerHarness, p: &str| h.sent.iter().filter(|s| s.body.starts_with(p)).count();
    assert!(
        has(&with, "SB") > 0,
        "no $SB: {:?}",
        with.sent
            .iter()
            .map(|s| (s.at_ms, s.body.as_str()))
            .collect::<Vec<_>>()
    );
    assert!(has(&with, "FE") > 0, "no $FE");
    assert!(has(&with, "SV") >= 2, "no synced $SV");
    let without = run(&ops, false);
    assert_eq!(control_frames(&with), control_frames(&without));
}

/// Shrunk from the CI run of ed0136a8, which failed on the minimum off time oracle: mode Off
/// at the very millisecond Nova's `$FE` closes the relay. No voltage reading is involved.
#[test]
fn off_as_the_relay_closes_keeps_the_minimum_off_time() {
    let ops = [
        Op::Off(true),
        Op::Advance(23_712),
        Op::Off(false),
        Op::Advance(11_534),
        Op::Off(true),
        Op::Advance(4_544),
        Op::Off(false),
        Op::Advance(30_000),
    ];
    let h = run(&ops, false);
    let resumes = h.sent.iter().filter(|s| s.body == "FE").count();
    assert_eq!(resumes, 2, "{:?}", control_frames(&h));
}
