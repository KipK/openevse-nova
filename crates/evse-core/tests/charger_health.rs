//! Scenarios of the change `m3-controller-health`, task 1.2 (delta `controller-health`): the
//! current that the controller lowers when it is hot, the lasting warning of a safety check that is
//! off, and that neither reaches a command (design D7).
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{config, normal, ChargerHarness};
use evse_core::charger::{ChargerState, Command};
use link_support::{line, FakeController, Override};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use rapi::link::{CheckState, Health, SafetyCheck};
use rapi::typed::FaultCounters;
use std::cell::Cell;

const ABSENT: i16 = -2560;
const HOT: [i16; 3] = [660, ABSENT, ABSENT];
/// Two periods of `$GP`: the temperature set in the fake is read.
const TEMPERATURE_READ_MS: u64 = 60_000;

/// Charging, a stored maximum of 24 A, at these temperatures.
fn controller(temperatures_dc: [i16; 3]) -> FakeController {
    let mut ctl = FakeController::charging_v9();
    ctl.eeprom_max_a = 24;
    ctl.capacity_a = 24;
    ctl.temperatures_dc = temperatures_dc;
    ctl
}

/// The controller applies `current_a` by itself and says so.
fn applies(h: &mut ChargerHarness, current_a: u8) {
    h.ctl.capacity_a = current_a;
    let at = format!("AT {:02x} 01 {current_a} 0040", h.ctl.state);
    h.inject(&line(&at));
}

/// Nova asks for 20 A, the controller applies 12 A.
fn reduced(ctl: FakeController) -> ChargerHarness {
    let mut h = ChargerHarness::started(ctl, 20_000);
    assert_eq!(h.ctl.capacity_a, 20);
    assert_eq!(limited_a(&h), None);
    applies(&mut h, 12);
    h
}

fn state(h: &ChargerHarness) -> ChargerState {
    h.ch.state(h.now)
}

fn limited_a(h: &ChargerHarness) -> Option<u8> {
    state(h).temperature_limited_a
}

fn set_limit(h: &mut ChargerHarness, limit_ma: u32) {
    h.command(Command::SetPermanentLimit { limit_ma }).unwrap();
}

// ---------------------------------------------------------------- the current lowered

#[test]
fn scenario_controller_throttles() {
    let mut h = reduced(controller(HOT));
    assert_eq!(limited_a(&h), Some(12));
    assert_eq!(state(&h).permitted_ma, 20_000);
    applies(&mut h, 6);
    assert_eq!(limited_a(&h), Some(6), "a quarter");
    applies(&mut h, 12);
    assert_eq!(limited_a(&h), Some(12), "back to half");
    h.advance(30_000);
    assert_eq!(limited_a(&h), Some(12), "it lasts");
}

#[test]
fn scenario_current_restored() {
    let mut h = reduced(controller(HOT));
    applies(&mut h, 20);
    assert_eq!(limited_a(&h), None);
    // It restores its own maximum: Nova takes it back to 20 A.
    applies(&mut h, 12);
    assert_eq!(limited_a(&h), Some(12));
    applies(&mut h, 24);
    assert_eq!((limited_a(&h), h.ctl.capacity_a), (None, 20));
}

#[test]
fn scenario_request_refused_while_hot() {
    let mut h = ChargerHarness::started(controller(HOT), 10_000);
    h.advance(3000);
    assert_eq!((limited_a(&h), h.ctl.capacity_a), (None, 10));
    h.ctl.override_next("SC", Override::Nk("10"));
    set_limit(&mut h, 16_000);
    assert_eq!(h.ctl.pending_overrides(), 0);
    assert_eq!(limited_a(&h), Some(10));
    assert_eq!(state(&h).permitted_ma, 16_000);
}

#[test]
fn target_change_while_hot() {
    let mut h = reduced(controller(HOT));
    set_limit(&mut h, 8_000);
    assert_eq!((limited_a(&h), h.ctl.capacity_a), (None, 8));
    h.ctl.override_next("SC", Override::Nk("8"));
    set_limit(&mut h, 20_000);
    assert_eq!(limited_a(&h), Some(8));
}

#[test]
fn scenario_target_already_low() {
    let mut h = ChargerHarness::started(controller(HOT), 6_000);
    assert_eq!((limited_a(&h), h.ctl.capacity_a), (None, 6));
    // Half of its maximum is above the target (F3): Nova lowers it again.
    applies(&mut h, 12);
    assert_eq!((limited_a(&h), h.ctl.capacity_a), (None, 6));
}

#[test]
fn scenario_cable_below_the_target() {
    let mut ctl = controller(HOT);
    ctl.ge_flags = 0x0040; // PP auto-ampacity
    ctl.pp_cable_a = Some(13);
    let mut h = ChargerHarness::started(ctl, 20_000);
    assert_eq!((limited_a(&h), h.ctl.capacity_a), (None, 13));
    applies(&mut h, 6);
    assert_eq!(limited_a(&h), Some(6), "half of the cable rating");
}

#[test]
fn scenario_cooling() {
    let mut h = reduced(controller(HOT));
    h.ctl.temperatures_dc = [630, ABSENT, ABSENT];
    h.advance(TEMPERATURE_READ_MS);
    assert_eq!(state(&h).temperature_dc.unwrap().value, 630);
    assert_eq!(limited_a(&h), Some(12));
    h.ctl.temperatures_dc = [620, ABSENT, ABSENT];
    h.advance(TEMPERATURE_READ_MS);
    assert_eq!(h.ctl.capacity_a, 12);
    assert_eq!(limited_a(&h), None);
}

#[test]
fn scenario_cold_controller_at_a_lower_current() {
    let h = reduced(controller([300, ABSENT, ABSENT]));
    assert_eq!(limited_a(&h), None);
}

#[test]
fn scenario_old_temperature() {
    let mut h = reduced(controller(HOT));
    h.ctl.absent.push("GP");
    h.advance(60_000);
    assert_eq!(limited_a(&h), Some(12));
    h.advance(60_000);
    assert!(state(&h).temperature_dc.unwrap().stale);
    assert_eq!((limited_a(&h), h.ctl.capacity_a), (None, 12));
}

#[test]
fn old_current_is_not_reported() {
    let mut h = reduced(controller(HOT));
    h.ctl.absent.push("GC");
    h.advance(10_000);
    assert_eq!(limited_a(&h), Some(12));
    h.advance(10_000);
    assert!(state(&h).controller_capacity_ma.unwrap().stale);
    assert_eq!(limited_a(&h), None);
}

#[test]
fn scenario_temperature_check_off() {
    let mut ctl = controller(HOT);
    ctl.ge_flags = 0x0400;
    let h = reduced(ctl);
    assert_eq!(limited_a(&h), None);
}

#[test]
fn nothing_is_reported_without_a_synced_link() {
    let mut h = reduced(controller(HOT));
    h.ctl.mute = true;
    h.advance_until(30_000, |h| h.health() == Health::Down);
    assert_eq!(limited_a(&h), None);
    h.ctl.mute = false;
    // Refused once: the resync waits 1 s before it goes on.
    h.ctl.override_next("GV", Override::Nk(""));
    h.ctl.override_next("SC", Override::Nk("12"));
    h.advance_until(30_000, |h| h.health() == Health::Syncing);
    assert_eq!(limited_a(&h), None);
    h.advance(10_000);
    assert_eq!((h.health(), limited_a(&h)), (Health::Up, Some(12)));
}

#[test]
fn nothing_is_reported_without_a_running_charge() {
    let mut h = reduced(controller(HOT));
    // The `$FS` is refused: state 0x03 goes on, but Nova wants no charge.
    h.ctl.override_next("FS", Override::Nk(""));
    h.command(Command::Pause).unwrap();
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0x03, 12));
    assert_eq!(limited_a(&h), None);
    // Unplugged.
    let mut h = reduced(controller(HOT));
    h.ctl.state = 0x01;
    h.ctl.awake_state = 0x01;
    h.ctl.override_next("SC", Override::Nk("12"));
    applies(&mut h, 12);
    assert_eq!((limited_a(&h), h.ctl.capacity_a), (None, 12));
}

// ---------------------------------------------------------------- display only (D7)

/// Something that happens to both controllers.
#[derive(Clone, Debug)]
enum Step {
    Advance(u64),
    /// The controller changes its current by itself.
    Applies(u8),
    /// The controller changes its current without a word, and answers it to the next `$SC`.
    Refuses(u8),
    Limit(u32),
    Pause,
    Resume,
    Reboot,
    /// The temperature check, in `$GE` after the next reboot.
    CheckOff(bool),
    /// The line is cut for this long.
    Cut(u64),
    /// `$GP` is refused, or answered again.
    NoTemperature(bool),
}

fn play(temperature_dc: i16, steps: &[Step]) -> (ChargerHarness, Vec<String>, bool) {
    let ctl = controller([temperature_dc, ABSENT, ABSENT]);
    let mut h = ChargerHarness::new(config(), normal(20_000), ctl);
    h.start();
    let mut decisions = Vec::new();
    let mut reported = false;
    for step in steps {
        match *step {
            Step::Advance(ms) => h.advance(ms),
            // The main loop does it, and says so; it answers the next `$SC` as usual.
            Step::Applies(a) => {
                if h.ctl.state != 0x00 {
                    h.ctl.clear_overrides();
                    h.ctl.capacity_a = a;
                    let at = h.ctl.at_line();
                    h.inject(&at);
                }
            }
            Step::Refuses(a) => {
                h.ctl.clear_overrides();
                h.ctl.capacity_a = a;
                let printed = if a == 6 { "6" } else { "12" };
                h.ctl.override_next("SC", Override::Nk(printed));
            }
            Step::Limit(ma) => set_limit(&mut h, ma),
            Step::Pause => h.command(Command::Pause).map_or((), |_| ()),
            Step::Resume => h.command(Command::Resume).map_or((), |_| ()),
            Step::Reboot => {
                h.ctl.clear_overrides();
                let bytes = h.ctl.boot(h.now, false);
                h.inject(&bytes);
            }
            // One bit: another one tells whose the button is.
            Step::CheckOff(true) => h.ctl.ge_flags |= 0x0400,
            Step::CheckOff(false) => h.ctl.ge_flags &= !0x0400,
            Step::Cut(ms) => {
                h.ctl.mute = true;
                h.advance(ms);
                h.ctl.mute = false;
            }
            Step::NoTemperature(none) => {
                h.ctl.absent.retain(|name| *name != "GP");
                if none {
                    h.ctl.absent.push("GP");
                }
            }
        }
        let s = state(&h);
        reported |= s.temperature_limited_a.is_some();
        decisions.push(format!(
            "{} {:?} {:?} {:?}",
            s.permitted_ma, s.closed, s.caps, s.requested
        ));
    }
    (h, decisions, reported)
}

/// The same frames at the same times, and the same decisions. Returns whether a reduction was
/// reported: only by the hot one.
fn assert_same_hot_and_cold(steps: &[Step]) -> bool {
    let (hot, hot_decisions, reported) = play(660, steps);
    let (cold, cold_decisions, cold_reported) = play(300, steps);
    assert_eq!(hot.ctl.log, cold.ctl.log);
    assert_eq!(hot_decisions, cold_decisions);
    assert!(!cold_reported);
    reported
}

#[test]
fn scenario_same_commands_hot_or_cold() {
    let steps = [
        Step::Advance(5000),
        Step::Applies(12),
        Step::Advance(40_000),
        Step::Refuses(12),
        Step::Limit(16_000),
        Step::Advance(10_000),
        Step::Pause,
        Step::Advance(5000),
        Step::Resume,
        Step::Advance(90_000),
        Step::Reboot,
        Step::Advance(20_000),
        Step::Applies(6),
        Step::Advance(20_000),
    ];
    assert!(assert_same_hot_and_cold(&steps));
}

/// Two inputs that the random test found when `Step::Applies` left a refusal pending.
#[test]
fn a_current_applied_during_a_cut_or_a_resync_is_corrected() {
    let while_paused = [
        Step::Pause,
        Step::Reboot,
        Step::Refuses(6),
        Step::Limit(6000),
        Step::Cut(5000),
        Step::Applies(7),
        Step::Advance(7000),
    ];
    let before_a_reboot = [
        Step::Pause,
        Step::Advance(5000),
        Step::Cut(15_570),
        Step::Advance(14_430),
        Step::Resume,
        Step::Applies(6),
        Step::Cut(30_000),
        Step::Reboot,
    ];
    assert_same_hot_and_cold(&while_paused);
    assert_same_hot_and_cold(&before_a_reboot);
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (0u64..40_000).prop_map(Step::Advance),
        3 => (6u8..=24).prop_map(Step::Applies),
        2 => prop::sample::select(vec![6, 12]).prop_map(Step::Refuses),
        2 => (6_000u32..=32_000).prop_map(Step::Limit),
        1 => Just(Step::Pause),
        1 => Just(Step::Resume),
        1 => Just(Step::Reboot),
        1 => any::<bool>().prop_map(Step::CheckOff),
        1 => (0u64..40_000).prop_map(Step::Cut),
        1 => any::<bool>().prop_map(Step::NoTemperature),
    ]
}

#[test]
fn the_report_never_reaches_a_command() {
    let reports = Cell::new(0u32);
    let mut runner = TestRunner::new(Config {
        source_file: Some(file!()),
        ..Config::default()
    });
    let result = runner.run(&prop::collection::vec(step(), 1..25), |steps| {
        let reported = assert_same_hot_and_cold(&steps);
        reports.set(reports.get() + u32::from(reported));
        Ok(())
    });
    if let Err(e) = result {
        panic!("{e}");
    }
    assert!(reports.get() > 20, "reported in {} runs", reports.get());
}

// ---------------------------------------------------------------- safety checks and counts

fn warns(h: &ChargerHarness) -> bool {
    h.ch.controller_health().safety_check_disabled()
}

fn check(h: &ChargerHarness, wanted: SafetyCheck) -> CheckState {
    let checks = h.ch.controller_health().checks;
    checks.iter().find(|(c, _)| *c == wanted).unwrap().1
}

#[test]
fn scenario_ground_check_off() {
    let mut ctl = FakeController::charging_v9();
    ctl.ge_flags = 0x0008;
    let mut h = ChargerHarness::new(config(), normal(16_000), ctl);
    assert!(!warns(&h), "nothing read yet");
    h.start();
    h.advance(60_000);
    assert!(warns(&h));
    assert_eq!(check(&h, SafetyCheck::Ground), CheckState::Off);
    // It lasts while the link is down.
    h.ctl.mute = true;
    h.advance_until(30_000, |h| h.health() == Health::Down);
    assert!(warns(&h));
    // Turned on again at the controller: seen at the next reading.
    h.ctl.mute = false;
    h.ctl.ge_flags &= !0x0008;
    h.advance(20_000);
    assert_eq!(h.health(), Health::Up);
    assert!(!warns(&h));
    assert_eq!(check(&h, SafetyCheck::Ground), CheckState::On);
}

#[test]
fn scenario_only_the_gfci_self_test_off() {
    let mut ctl = FakeController::charging_v9();
    ctl.ge_flags = 0x0200;
    let h = ChargerHarness::started(ctl, 16_000);
    assert_eq!(check(&h, SafetyCheck::GfiSelfTest), CheckState::Off);
    assert!(!warns(&h));
}

/// Neither the counts nor their refusal changes the charge.
#[test]
fn fault_counts_are_reported_beside_the_charge() {
    let mut ctl = FakeController::charging_v9();
    ctl.fault_counts = [0, 0xe, 0];
    let counted = ChargerHarness::started(ctl.clone(), 16_000);
    assert_eq!(
        counted.ch.controller_health().fault_counters,
        Some(FaultCounters {
            gfi_trips: 0,
            no_ground_trips: 14,
            stuck_relay_trips: 0,
        })
    );
    ctl.absent.push("GF");
    let refused = ChargerHarness::started(ctl, 16_000);
    assert_eq!(refused.ch.controller_health().fault_counters, None);
    assert_eq!(refused.ctl.log, counted.ctl.log);
    assert_eq!(state(&refused).status, state(&counted).status);
}
