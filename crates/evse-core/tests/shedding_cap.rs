//! Scenarios of `load-shedding` on the shedder alone (change `m2-load-shedding`, tasks 3.6
//! to 3.9). The charger and its resume rules are in `charger_shedding.rs`.
//!
//! 9,000 W at 230 V: 1,000 W of headroom is 4,347 mA.

mod shedding_support;

use evse_core::constraints::CapState;
use evse_core::measurement::{Quantity, RawReading};
use evse_core::shedding::inputs::InputStatus;
use evse_core::shedding::shedder::{Reason, SheddingState};
use evse_core::shedding::{Fallback, Settings};
use shedding_support::*;

fn with_filter(rise_filter_s: u16) -> Settings {
    Settings {
        rise_filter_s,
        ..limits(9_000, 0)
    }
}

/// 10 A at the limit, the cap in force 10,000 mA, then a rise filter of `rise_filter_s`.
fn at_10_a(rise_filter_s: u16) -> Unit {
    let mut u = Unit::charging(with_filter(0), 10_000);
    u.settle(&[(GridPower, 9_000)]);
    assert_eq!(u.cap(), Some(10_000));
    u.settings.rise_filter_s = rise_filter_s;
    u.turn();
    u
}

fn with_stop() -> Settings {
    Settings {
        fallback: Fallback::Stop,
        ..limits(9_000, 0)
    }
}

// ---- 3.6: limits and the cap of one reading ------------------------------------------------

#[test]
fn scenario_both_limits_active() {
    let mut u = Unit::charging(limits(9_000, 40_000), 10_000);
    // 20,000 mA from the power, 14,000 mA from the current.
    u.settle(&[(GridPower, 6_700), (GridCurrentL1, 36_000)]);
    assert_eq!(u.state(), CapState::Fresh { value_ma: 14_000 });
    // Each alone.
    let mut u = Unit::charging(limits(9_000, 0), 10_000);
    u.settle(&[(GridPower, 6_700), (GridCurrentL1, 36_000)]);
    assert_eq!(u.cap(), Some(20_000));
    assert_eq!(u.inputs()[1], None);
}

#[test]
fn scenario_three_phase_with_one_current_topic_missing() {
    let mut u = Unit::charging(limits(0, 32_000), 10_000);
    u.phases = 3;
    u.configured = bits(&[GridCurrentL1, GridCurrentL2]);
    for _ in 0..3 {
        u.put(GridCurrentL1, 12_000);
        u.put(GridCurrentL2, 12_000);
        u.turn();
        u.run(5_000);
    }
    assert_eq!(u.reason(), Some(Reason::InputMissing));
    assert_eq!(u.state(), CapState::Stale { value_ma: 6_000 });
    assert_eq!(statuses(&u), [None, LIVE, LIVE, MISSING]);
}

/// Both limits set on one phase, only `topic` configured and live at `value`, 10 A drawn.
fn one_limit_without_its_topic(topic: Quantity, value: i32) -> Unit {
    let mut u = Unit::charging(limits(9_000, 60_000), 10_000);
    u.configured = bits(&[topic]);
    for _ in 0..3 {
        u.live(topic, value);
        u.run(5_000);
    }
    u
}

fn statuses(u: &Unit) -> [Option<InputStatus>; 4] {
    u.inputs().map(|i| i.map(|i| i.status))
}

const LIVE: Option<InputStatus> = Some(InputStatus::Live);
const MISSING: Option<InputStatus> = Some(InputStatus::Missing);

/// Owner's decision F1: the power limit is not ignored because the current one can be checked.
#[test]
fn scenario_power_limit_without_its_topic() {
    let mut u = one_limit_without_its_topic(GridCurrentL1, 20_000);
    assert_eq!(u.reason(), Some(Reason::InputMissing));
    assert_eq!(statuses(&u), [MISSING, LIVE, None, None]);
    assert_eq!(u.status().power_limit_w, Some(9_000));
    assert_eq!(u.state(), CapState::Stale { value_ma: 6_000 });
    u.settings.fallback = Fallback::Stop;
    u.turn();
    assert_eq!(u.state(), CapState::Stale { value_ma: 0 });
}

#[test]
fn scenario_current_limit_without_its_topics() {
    let mut u = one_limit_without_its_topic(GridPower, 3_000);
    assert_eq!(u.reason(), Some(Reason::InputMissing));
    assert_eq!(statuses(&u), [LIVE, MISSING, None, None]);
    assert_eq!(u.state(), CapState::Stale { value_ma: 6_000 });
    u.phases = 3;
    u.turn();
    assert_eq!(u.reason(), Some(Reason::InputMissing));
    assert_eq!(statuses(&u), [LIVE, MISSING, MISSING, MISSING]);
}

#[test]
fn the_other_live_input_still_lowers_beside_a_missing_one() {
    // 10 A drawn, 6 A over the 60 A of the phase.
    let u = one_limit_without_its_topic(GridCurrentL1, 66_000);
    assert_eq!(u.state(), CapState::Stale { value_ma: 4_000 });
    // 10 A drawn, 1,150 W over the 9,000 W.
    let u = one_limit_without_its_topic(GridPower, 10_150);
    assert_eq!(u.state(), CapState::Stale { value_ma: 5_000 });
}

/// The dynamic limit only lowers a power limit that is set: alone it needs no topic and does
/// nothing.
#[test]
fn a_dynamic_limit_without_a_power_limit_is_not_used() {
    let mut u = Unit::charging(limits(0, 60_000), 10_000);
    u.configured = bits(&[GridPowerLimit, GridCurrentL1]);
    u.put(GridPowerLimit, 1_000);
    u.settle(&[(GridCurrentL1, 20_000)]);
    assert_eq!(u.state(), CapState::Fresh { value_ma: 50_000 });
    assert_eq!(statuses(&u), [None, LIVE, None, None]);
    assert_eq!(u.status().power_limit_w, None);
}

/// D3 for every set of topics, limits and phase count, the configured topics live.
#[test]
fn a_set_limit_needs_all_its_topics() {
    let topics = [GridPower, GridCurrentL1, GridCurrentL2, GridCurrentL3];
    for (power_w, current_ma) in [(9_000, 0), (0, 60_000), (9_000, 60_000)] {
        for phases in [1, 3] {
            let mut needed = Vec::new();
            if power_w > 0 {
                needed.push(GridPower);
            }
            if current_ma > 0 {
                needed.extend(&topics[1..=phases]);
            }
            for set in 0..16 {
                let has = |i: usize| set & (1 << i) != 0;
                let configured: Vec<_> = (0..4).filter(|&i| has(i)).map(|i| topics[i]).collect();
                let mut u = Unit::charging(limits(power_w, current_ma), 10_000);
                u.phases = phases as u8;
                u.configured = bits(&configured);
                for _ in 0..3 {
                    for &q in &configured {
                        u.put(q, 1_000);
                    }
                    u.turn();
                    u.run(5_000);
                }
                let found = needed.iter().filter(|q| configured.contains(q)).count();
                let reason = match found {
                    0 => Some(Reason::NoSource),
                    n if n < needed.len() => Some(Reason::InputMissing),
                    _ => None,
                };
                let case = (power_w, current_ma, phases, &configured);
                assert_eq!(u.reason(), reason, "{case:?}");
                let shown = if found == 0 { 0 } else { needed.len() };
                assert_eq!(u.inputs().iter().flatten().count(), shown, "{case:?}");
            }
        }
    }
}

#[test]
fn scenario_dynamic_limit_lowers() {
    let mut u = Unit::charging(limits(9_000, 0), 10_000);
    u.put(GridPowerLimit, 6_000);
    u.settle(&[(GridPower, 6_000)]);
    assert_eq!(u.status().power_limit_w, Some(6_000));
    assert_eq!(u.cap(), Some(10_000));
}

#[test]
fn scenario_dynamic_limit_above_the_configured_one() {
    let mut u = Unit::charging(limits(9_000, 0), 10_000);
    u.put(GridPowerLimit, 12_000);
    u.settle(&[(GridPower, 9_000)]);
    assert_eq!(u.status().power_limit_w, Some(9_000));
    assert_eq!(u.cap(), Some(10_000));
}

#[test]
fn scenario_single_phase_headroom() {
    let mut u = Unit::charging(limits(9_000, 0), 10_000);
    u.settle(&[(GridPower, 5_000)]);
    assert_eq!(u.cap(), Some(27_391));
}

#[test]
fn scenario_house_exporting() {
    let mut u = Unit::charging(limits(9_000, 0), 6_000);
    u.phases = 3;
    u.settle(&[(GridPower, -3_000)]);
    assert_eq!(u.cap(), Some(23_391));
}

#[test]
fn scenario_three_phase_current_limit() {
    let mut u = Unit::charging(limits(0, 32_000), 10_000);
    u.phases = 3;
    u.settle(&[
        (GridCurrentL1, 22_000),
        (GridCurrentL2, 30_000),
        (GridCurrentL3, 18_000),
    ]);
    assert_eq!(u.cap(), Some(12_000));
    // The sign of a meter is not known: the magnitude counts.
    u.settle(&[
        (GridCurrentL1, 22_000),
        (GridCurrentL2, -30_000),
        (GridCurrentL3, 18_000),
    ]);
    assert_eq!(u.cap(), Some(12_000));
}

#[test]
fn scenario_single_phase_charger_on_the_phase_it_uses() {
    let mut u = Unit::charging(limits(0, 40_000), 16_000);
    // L2 over the limit and L3 dead do not count.
    u.settle(&[(GridCurrentL1, 35_000), (GridCurrentL2, 90_000)]);
    assert_eq!(u.cap(), Some(21_000));
    assert_eq!(u.inputs()[2..], [None, None]);
}

#[test]
fn scenario_grid_power_at_the_limit() {
    for voltage_mv in [80_000, 120_000, 230_000, 400_000, 480_000] {
        for phases in [1, 3] {
            let mut u = Unit::charging(limits(9_000, 0), 16_000);
            u.voltage_mv = voltage_mv;
            u.phases = phases;
            u.settle(&[(GridPower, 9_000)]);
            assert_eq!(u.cap(), Some(16_000), "{voltage_mv} mV, {phases}");
        }
    }
}

#[test]
fn the_current_cap_never_depends_on_the_voltage() {
    for voltage_mv in [80_000, 230_000, 480_000] {
        let mut u = Unit::charging(limits(0, 32_000), 16_000);
        u.voltage_mv = voltage_mv;
        u.settle(&[(GridCurrentL1, 20_000)]);
        assert_eq!(u.cap(), Some(28_000));
    }
}

#[test]
fn scenario_voltage_changes_between_two_power_readings() {
    let mut u = Unit::charging(limits(9_000, 0), 16_000);
    u.voltage_mv = 400_000;
    u.settle(&[(GridPower, 8_000)]);
    assert_eq!(u.cap(), Some(18_500));
    // Only the headroom scales; the rise passes its filter and waits for a reading.
    u.voltage_mv = 230_000;
    u.run_with(9_000, |u| assert_eq!(u.cap(), Some(18_500)));
    u.live(GridPower, 8_000);
    assert_eq!(u.cap(), Some(20_347));
}

// ---- 3.6: falls and rises ------------------------------------------------------------------

#[test]
fn a_reading_over_its_limit_lowers_in_the_turn_that_reads_it() {
    let mut u = Unit::charging(limits(9_000, 0), 16_000);
    u.settle(&[(GridPower, 7_000)]);
    assert_eq!(u.cap(), Some(24_695));
    u.live(GridPower, 9_920);
    assert_eq!(u.cap(), Some(12_000));
}

#[test]
fn a_reading_within_its_limits_lowers_after_7_to_9_s() {
    let mut u = Unit::charging(limits(9_000, 0), 10_000);
    u.settle(&[(GridPower, 5_000)]);
    u.live(GridPower, 6_700);
    u.run(6_750);
    assert_eq!(u.cap(), Some(27_391));
    u.run(2_250);
    assert_eq!(u.cap(), Some(20_000));
}

#[test]
fn during_a_pause_every_fall_is_at_once() {
    let mut u = Unit::charging(limits(9_000, 0), 0);
    u.settle(&[(GridPower, 5_000)]);
    assert_eq!(u.cap(), Some(17_391));
    u.live(GridPower, 7_160);
    assert_eq!(u.cap(), Some(8_000));
}

#[test]
fn scenario_vehicle_starts_at_its_cap() {
    let mut u = Unit::charging(limits(9_000, 0), 0);
    u.settle(&[(GridPower, 5_500)]);
    assert_eq!(u.cap(), Some(15_217));
    // The charge starts at 15 A; the grid shows it, `$GG` 3 s later.
    u.commanded_ma = 15_000;
    let ramp = |ms: u64| (ms / 1_000 * 3_000).min(15_000) as i32;
    let start = u.now;
    for second in 1u64..=30 {
        let at = second * 1_000;
        u.meter_ma = Some(ramp(at.saturating_sub(3_000)));
        u.put(GridPower, 5_500 + ramp(at) * 230 / 1_000);
        u.run_with(1_000, |u| {
            assert_eq!(u.cap(), Some(15_217), "at {}", u.now - start);
        });
    }
}

#[test]
fn scenario_reading_taken_while_the_vehicle_slows_down() {
    let mut u = Unit::charging(limits(9_000, 0), 16_000);
    u.settle(&[(GridPower, 9_000)]);
    u.live(GridPower, 10_380);
    assert_eq!(u.cap(), Some(10_000));
    u.commanded_ma = 10_000;
    u.meter_ma = Some(8_000);
    u.run(5_000);
    u.live(GridPower, 10_680);
    assert_eq!(u.cap(), Some(8_695));
}

#[test]
fn scenario_ev_ramping_up_before_a_rise() {
    let mut u = Unit::charging(limits(9_000, 0), 6_000);
    u.settle(&[(GridPower, 9_000)]);
    assert_eq!(u.cap(), Some(6_000));
    u.commanded_ma = 32_000;
    u.run(2_000);
    u.meter_ma = Some(16_000);
    u.run(8_000);
    // 1,000 W left: 10,347 mA with 6 A, 20,347 mA with 16 A.
    u.live(GridPower, 8_000);
    u.run_with(9_000, |u| assert_eq!(u.cap(), Some(6_000)));
    u.live(GridPower, 8_000);
    assert_eq!(u.cap(), Some(10_347));
}

#[test]
fn scenario_settings_change_during_a_charge() {
    let mut u = Unit::charging(limits(9_000, 0), 10_000);
    u.settle(&[(GridPower, 6_240)]);
    assert_eq!(u.cap(), Some(22_000));
    // Three phases: the next turn computes with them, and the fall takes its 7 s.
    u.phases = 3;
    u.run_with(9_000, |u| assert_eq!(u.reason(), None));
    assert_eq!(u.cap(), Some(14_000));
    // A lower limit that the kept reading exceeds: at once.
    u.settings.power_limit_w = 5_550;
    u.run(STEP_MS);
    assert_eq!(u.cap(), Some(9_000));
    assert_eq!(u.reason(), None);
}

/// Grid power = house + the vehicle's true draw; Nova commands whole amps under the cap, and
/// the single-phase vehicle follows.
fn closed_loop_reads_high(phases: u8, limit_w: u32) {
    const HOUSE_W: i32 = 5_000;
    let mut u = Unit::charging(limits(9_000, 0), 16_000);
    u.phases = phases;
    u.meter_ma = Some(17_600);
    let grid = |u: &Unit| HOUSE_W + u.commanded_ma as i32 / 1_000 * 230;
    // Live first, with room: the fallback would lower too.
    let present = grid(&u);
    u.settings.power_limit_w = 12_000;
    u.settle(&[(GridPower, present)]);
    u.settings.power_limit_w = limit_w;
    let mut readings = 0;
    while grid(&u) > limit_w as i32 {
        readings += 1;
        assert!(readings < 12);
        let before = u.commanded_ma;
        let w = grid(&u);
        u.live(GridPower, w);
        assert_eq!(u.reason(), None);
        let cap = u.cap().unwrap();
        u.commanded_ma = cap / 1_000 * 1_000;
        assert!(u.commanded_ma < before, "{cap} after {before}");
        u.meter_ma = Some((u.commanded_ma + u.commanded_ma / 10) as i32);
        u.run(15_000);
    }
    assert!(readings > 0);
}

#[test]
fn scenario_controller_current_reads_too_high() {
    // 1,680 W over, then 180 W: 10 % of 16 A hides more than that.
    for limit_w in [7_000, 8_500] {
        closed_loop_reads_high(1, limit_w);
        // A single-phase vehicle on a three-phase charger needs more steps, never none.
        closed_loop_reads_high(3, limit_w);
    }
}

#[test]
fn scenario_dynamic_limit_lowered_under_the_present_load() {
    let mut u = Unit::charging(limits(9_000, 0), 16_000);
    u.settle(&[(GridPower, 8_000)]);
    assert_eq!(u.cap(), Some(20_347));
    u.live(GridPowerLimit, 6_000);
    // 2,000 W over at once.
    assert_eq!(u.cap(), Some(7_304));
}

#[test]
fn enabled_while_the_vehicle_ramps_lowers_nothing_before_7_s() {
    // Shedding off, readings already live, the vehicle on its way up under 32 A.
    let mut u = Unit::charging(Settings::DISABLED, 6_000);
    for _ in 0..2 {
        u.live(GridPower, 7_000);
        u.run(6_000);
    }
    u.commanded_ma = 32_000;
    u.settings = limits(9_000, 0);
    let start = u.now;
    for second in 1..=12 {
        u.meter_ma = Some(6_000 + second * 2_000);
        u.put(GridPower, (7_000 + second * 460).min(8_990));
        u.run_with(1_000, |u| {
            if u.now - start <= 7_000 {
                assert_eq!(u.state(), CapState::Absent, "at {}", u.now - start);
            }
            if u.now - start >= 8_000 {
                assert!(matches!(u.state(), CapState::Fresh { .. }));
            }
        });
    }
}

#[test]
fn the_first_reading_after_enabling_knows_the_vehicles_current() {
    // Followed while disabled: 16 A before, one reading over the limit right after.
    let mut u = Unit::charging(Settings::DISABLED, 16_000);
    for _ in 0..2 {
        u.live(GridPower, 8_000);
        u.run(6_000);
    }
    u.settings = limits(9_000, 0);
    u.live(GridPower, 9_230);
    assert_eq!(u.state(), CapState::Fresh { value_ma: 15_000 });
}

// ---- 3.6: `$GG` silent (D4.1, D4.3, safety re-check N1) --------------------------------------

#[test]
fn scenario_controller_current_lost_for_a_few_seconds() {
    let mut u = Unit::charging(limits(9_000, 0), 16_000);
    // The cap is the vehicle's own current: the worst place for a wrong fall.
    u.settle(&[(GridPower, 9_000)]);
    assert_eq!(u.cap(), Some(16_000));
    u.meter_ma = None;
    u.run_with(4_000, |u| assert_eq!(u.cap(), Some(16_000)));
    u.put(GridPower, 9_000);
    u.run_with(2_000, |u| assert_eq!(u.cap(), Some(16_000)));
    u.meter_ma = Some(16_000);
    u.run_with(30_000, |u| assert_eq!(u.cap(), Some(16_000)));
}

#[test]
fn a_reading_within_its_limits_never_lowers_below_the_command_while_gg_is_silent() {
    // The vehicle ramps unseen: 10 A was the last value, 32 A is commanded and drawn.
    let mut u = Unit::charging(limits(9_000, 0), 10_000);
    u.commanded_ma = 32_000;
    u.settle(&[(GridPower, 3_000)]);
    u.meter_ma = None;
    u.run(3_000);
    for _ in 0..10 {
        // 1,000 + 32 A × 230 V.
        u.put(GridPower, 8_360);
        u.run_with(5_000, |u| {
            assert!(u.cap().unwrap() >= 32_000, "{:?}", u.cap())
        });
    }
}

#[test]
fn scenario_vehicle_stops_while_the_controller_current_is_lost() {
    let mut u = Unit::charging(limits(9_000, 0), 26_000);
    // House 3,020 W: at the limit with the vehicle.
    u.settle(&[(GridPower, 9_000)]);
    assert_eq!(u.cap(), Some(26_000));
    u.meter_ma = None;
    // The vehicle stopped. With 0 A the cap is 26,000 mA; with the 26 A it no longer draws it
    // would be 52,000 mA.
    u.run(500);
    for _ in 0..6 {
        u.put(GridPower, 3_020);
        u.run_with(2_000, |u| {
            assert!(u.cap().unwrap() <= 26_000, "{:?}", u.cap())
        });
    }
    // Back, at 0 A.
    u.meter_ma = Some(0);
    u.put(GridPower, 3_020);
    u.run_with(30_000, |u| assert!(u.cap().unwrap() <= 26_000));
}

#[test]
fn scenario_vehicle_under_its_pilot_while_the_controller_current_is_lost() {
    let mut u = Unit::charging(limits(9_000, 0), 10_000);
    u.commanded_ma = 32_000;
    u.settle(&[(GridPower, 4_000)]);
    u.meter_ma = None;
    u.run(20_000);
    u.live(GridPower, 9_900);
    assert_eq!(u.cap(), Some(6_086));
}

// ---- 3.7: fallback, reasons, timing --------------------------------------------------------

#[test]
fn scenario_shedding_on_with_mqtt_disabled() {
    let mut u = Unit::new(with_stop(), 16_000);
    u.configured = 0;
    u.turn();
    assert_eq!(u.reason(), Some(Reason::NoSource));
    assert_eq!(u.state(), CapState::Stale { value_ma: 0 });
    assert_eq!(u.inputs(), [None; 4]);
    assert_eq!(u.status().power_limit_w, None);
}

/// INV1: the cap with a needed input not `live` is at most the fallback value.
fn feed_stops(settings: Settings, fallback: CapState) {
    let mut u = Unit::charging(settings, 16_000);
    u.settle(&[(GridPower, 8_000)]);
    u.live(GridPower, 8_000);
    let last = u.now;
    u.run(60_000);
    assert_eq!(u.state(), CapState::Fresh { value_ma: 20_347 });
    u.run(1_000);
    assert_eq!(u.now - last, 61_000);
    assert_eq!(u.state(), fallback);
    assert_eq!(u.reason(), Some(Reason::InputStale));
    // The dead reading moves nothing any more.
    u.run_with(300_000, |u| assert_eq!(u.state(), fallback));
}

#[test]
fn scenario_meter_feed_stops_fallback_stop() {
    feed_stops(with_stop(), CapState::Stale { value_ma: 0 });
}

#[test]
fn scenario_meter_feed_stops_fallback_min() {
    feed_stops(limits(9_000, 0), CapState::Stale { value_ma: 6_000 });
}

/// INV1: a new limit does not make a stale reading count again.
#[test]
fn a_stale_reading_moves_nothing_under_a_lower_limit() {
    let mut u = Unit::charging(limits(9_000, 0), 16_000);
    u.settle(&[(GridPower, 8_000)]);
    u.run(61_000);
    u.live(GridPowerLimit, 1_000);
    u.run_with(20_000, |u| {
        assert_eq!(u.state(), CapState::Stale { value_ma: 6_000 });
    });
}

#[test]
fn scenario_boot() {
    let mut u = Unit::new(with_stop(), 0);
    u.turn();
    assert_eq!(u.state(), CapState::Stale { value_ma: 0 });
    assert_eq!(u.reason(), Some(Reason::WaitingReadings));
    u.run(1_000);
    u.live(GridPower, 1_000);
    u.run_with(4_750, |u| assert_eq!(u.cap(), Some(0)));
    u.run(250);
    u.live(GridPower, 1_000);
    assert_eq!(u.state(), CapState::Fresh { value_ma: 34_782 });
}

#[test]
fn scenario_first_live_reading_as_high_as_the_retained_one() {
    let mut u = Unit::new(limits(9_000, 0), 0);
    u.retained(GridPower, 8_000);
    assert_eq!(u.cap(), Some(4_347));
    u.run(3_000);
    u.put(GridPower, 8_000);
    u.run_with(120_000, |u| assert_eq!(u.cap(), Some(4_347)));
    assert_eq!(u.inputs()[0].map(|i| i.retained), Some(false));
}

#[test]
fn scenario_mqtt_settings_saved_during_a_low_cap() {
    let mut u = Unit::charging(limits(9_000, 0), 0);
    u.settle(&[(GridPower, 8_310)]);
    assert_eq!(u.state(), CapState::Fresh { value_ma: 3_000 });
    u.rev += 1;
    u.cells = [None; Quantity::COUNT];
    u.turn();
    // In the same turn: the fallback, at the cap in force.
    assert_eq!(u.state(), CapState::Stale { value_ma: 3_000 });
    assert_eq!(u.reason(), Some(Reason::WaitingReadings));
    u.live(GridPower, 1_000);
    u.run_with(5_000, |u| assert_eq!(u.cap(), Some(3_000)));
    u.live(GridPower, 1_000);
    assert_eq!(u.state(), CapState::Fresh { value_ma: 34_782 });
}

#[test]
fn a_rev_change_after_live_readings_gives_the_fallback_in_the_same_turn() {
    let mut u = Unit::charging(with_stop(), 16_000);
    u.settle(&[(GridPower, 5_000)]);
    u.rev += 1;
    u.cells = [None; Quantity::COUNT];
    u.turn();
    assert_eq!(u.state(), CapState::Stale { value_ma: 0 });
}

#[test]
fn scenario_fallback_stop_changed_to_min_with_a_dead_meter() {
    let mut u = Unit::new(with_stop(), 0);
    u.run(10_000);
    assert_eq!(u.cap(), Some(0));
    u.settings.fallback = Fallback::Min;
    u.turn();
    assert_eq!(u.state(), CapState::Stale { value_ma: 6_000 });

    // A lower cap in force before the stop comes back, not 6 A.
    let mut u = Unit::charging(with_stop(), 0);
    u.settle(&[(GridPower, 8_310)]);
    u.run(61_000);
    assert_eq!(u.state(), CapState::Stale { value_ma: 0 });
    u.settings.fallback = Fallback::Min;
    u.turn();
    assert_eq!(u.state(), CapState::Stale { value_ma: 3_000 });
}

/// INV8.
#[test]
fn an_error_gives_the_fallback_in_the_turn_that_reads_it() {
    for implausible in [false, true] {
        for (settings, cap) in [(with_stop(), 0), (limits(9_000, 0), 6_000)] {
            let mut u = Unit::charging(settings, 16_000);
            u.settle(&[(GridPower, 5_000)]);
            if implausible {
                u.live(GridPower, 900_000);
            } else {
                u.error(GridPower);
            }
            assert_eq!(u.state(), CapState::Stale { value_ma: cap });
            assert_eq!(u.reason(), Some(Reason::InputError));
        }
    }
}

#[test]
fn a_live_error_does_not_replace_a_retained_value() {
    let mut u = Unit::new(limits(9_000, 0), 0);
    u.retained(GridPower, 8_000);
    u.run(1_000);
    u.error(GridPower);
    assert_eq!(u.cap(), Some(4_347));
    assert_eq!(u.reason(), Some(Reason::InputError));
}

#[test]
fn min_with_a_slow_meter_and_one_high_reading_keeps_the_pause() {
    let mut u = Unit::new(limits(9_000, 0), 0);
    u.live(GridPower, 8_310);
    assert_eq!(u.cap(), Some(3_000));
    // Every 90 s with a delay of 60 s: never live, low readings do not raise it.
    for _ in 0..5 {
        u.run_with(90_000, |u| assert_eq!(u.cap(), Some(3_000)));
        u.live(GridPower, 1_000);
    }
}

#[test]
fn the_first_reason_of_the_order_is_reported() {
    let unreadable = Settings::UNREADABLE;
    let mut u = Unit::new(unreadable, 0);
    u.configured = 0;
    u.turn();
    assert_eq!(u.reason(), Some(Reason::SettingsUnreadable));
    assert_eq!(u.state(), CapState::Stale { value_ma: 0 });

    // Three phases and power, L3 without a topic; every cause at once, removed in order.
    let mut u = Unit::new(limits(9_000, 32_000), 0);
    u.phases = 3;
    u.configured = 0;
    u.turn();
    assert_eq!(u.reason(), Some(Reason::NoSource));
    u.configured = bits(&[GridPower, GridCurrentL1, GridCurrentL2]);
    u.live(GridCurrentL2, 1_000);
    u.run(61_000);
    u.error(GridCurrentL1);
    assert_eq!(u.reason(), Some(Reason::InputMissing));
    u.configured = ALL_TOPICS;
    u.turn();
    assert_eq!(u.reason(), Some(Reason::InputError));
    u.live(GridCurrentL1, 1_000);
    assert_eq!(u.reason(), Some(Reason::InputStale));
    u.live(GridCurrentL2, 1_000);
    assert_eq!(u.reason(), Some(Reason::WaitingReadings));
    u.settle(&[
        (GridPower, 1_000),
        (GridCurrentL1, 1_000),
        (GridCurrentL2, 1_000),
        (GridCurrentL3, 1_000),
    ]);
    assert_eq!(u.reason(), None);
}

#[test]
fn disabling_drops_the_cap_and_enabling_starts_without_one() {
    let mut u = Unit::charging(limits(9_000, 0), 10_000);
    u.settle(&[(GridPower, 6_700)]);
    u.settings.enabled = false;
    u.turn();
    assert_eq!(u.state(), CapState::Absent);
    assert_eq!(u.status().state, SheddingState::Off);
    assert_eq!(u.inputs(), [None; 4]);
    u.settings.enabled = true;
    u.turn();
    assert_eq!(u.state(), CapState::Absent);
    assert_eq!(u.status().state, SheddingState::Active);
}

// ---- 3.8: rise filter ----------------------------------------------------------------------

/// Reads each value every `every_ms` from now on, the first after `offset_ms`. Until the cap
/// rises, for 200 s at most: how long, and the new cap. It never rises in a turn without a
/// reading (INV5).
fn rise(u: &mut Unit, feeds: &[(Quantity, i32, u64, u64)]) -> Option<(u64, u32)> {
    let (start, before) = (u.now, u.cap().unwrap());
    while u.now - start < 200_000 {
        let since = u.now - start;
        let due = |&&(_, _, every_ms, offset_ms): &&(Quantity, i32, u64, u64)| {
            since >= offset_ms && (since - offset_ms).is_multiple_of(every_ms)
        };
        let mut read = false;
        for &(q, value, ..) in feeds.iter().filter(due) {
            u.put(q, value);
            read = true;
        }
        if read {
            u.turn();
            if u.cap() != Some(before) {
                return Some((since, u.cap().unwrap()));
            }
        }
        u.run_with(STEP_MS, |u| {
            assert_eq!(u.cap(), Some(before), "{} ms", u.now - start)
        });
    }
    None
}

#[test]
fn scenario_load_drops() {
    let mut u = at_10_a(60);
    assert_eq!(
        rise(&mut u, &[(GridPower, 6_700, 10_000, 0)]),
        Some((70_000, 20_000))
    );
}

#[test]
fn scenario_filter_off() {
    let mut u = at_10_a(0);
    assert_eq!(
        rise(&mut u, &[(GridPower, 6_700, 1_000, 0)]),
        Some((8_000, 20_000))
    );
}

/// INV5: from the first reading that shows the room, with any filter and interval, the rise
/// comes with a later reading, one interval after the end of the filter time at most.
#[test]
fn no_rise_between_two_readings() {
    for rise_filter_s in [0, 7, 20, 60] {
        let window_ms = u64::from(rise_filter_s.max(7)) * 1_000;
        for every_ms in [1_000, 2_000, 10_000, 30_000] {
            let mut u = at_10_a(rise_filter_s);
            let (after_ms, cap) = rise(&mut u, &[(GridPower, 6_700, every_ms, 0)]).unwrap();
            let case = (rise_filter_s, every_ms, after_ms);
            assert_eq!(cap, 20_000, "{case:?}");
            assert!(after_ms >= window_ms.max(every_ms), "{case:?}");
            assert!(after_ms <= window_ms * 9 / 8 + every_ms, "{case:?}");
        }
    }
}

/// A meter can measure the bottom of a dip that `$GG`, a mean, never shows.
#[test]
fn scenario_one_low_reading_between_two_high_ones() {
    for rise_filter_s in [0, 7, 20, 60] {
        let mut u = at_10_a(rise_filter_s);
        for _ in 0..3 {
            for value in [6_700, 9_000] {
                u.live(GridPower, value);
                u.run_with(30_000, |u| assert_eq!(u.cap(), Some(10_000)));
            }
        }
    }
}

/// A reading of another input confirms nothing.
#[test]
fn scenario_two_inputs_out_of_step() {
    // 10 A drawn, no room on L1.
    let two = |power_w| {
        let mut u = Unit::charging(limits(12_000, 40_000), 10_000);
        u.settle(&[(GridPower, power_w), (GridCurrentL1, 40_000)]);
        assert_eq!(u.cap(), Some(10_000));
        u
    };
    let mut u = two(7_400);
    u.live(GridCurrentL1, 30_000);
    for _ in 0..25 {
        u.run(1_000);
        u.live(GridPower, 7_400);
        assert_eq!(u.cap(), Some(10_000));
    }
    u.live(GridCurrentL1, 40_000);
    u.run_with(20_000, |u| assert_eq!(u.cap(), Some(10_000)));
    // Both had no room, and each confirms its own: never blocked, whichever comes first.
    for (power, l1, after_ms) in [
        ((1_000, 0), (30_000, 0), 30_000),
        ((30_000, 0), (1_000, 0), 30_000),
        ((30_000, 10_000), (30_000, 0), 40_000),
        ((10_000, 3_000), (10_000, 0), 13_000),
    ] {
        let feeds = [
            (GridPower, 9_700, power.0, power.1),
            (GridCurrentL1, 30_000, l1.0, l1.1),
        ];
        let case = (power, l1);
        let risen = rise(&mut two(12_000), &feeds);
        assert_eq!(risen, Some((after_ms, 20_000)), "{case:?}");
    }
}

/// More room without a measurement: the rise waits for one.
#[test]
fn scenario_dynamic_limit_raised_while_charging() {
    let mut u = Unit::charging(limits(9_000, 0), 10_000);
    u.put(GridPowerLimit, 6_000);
    u.settle(&[(GridPower, 6_000)]);
    assert_eq!(u.cap(), Some(10_000));
    u.live(GridPowerLimit, 8_300);
    assert_eq!(u.status().power_limit_w, Some(8_300));
    u.run_with(20_000, |u| assert_eq!(u.cap(), Some(10_000)));
    u.live(GridPowerLimit, 8_300);
    assert_eq!(u.cap(), Some(10_000));
    u.live(GridPower, 6_000);
    assert_eq!(u.cap(), Some(20_000));
}

#[test]
fn scenario_meter_back_after_a_stop() {
    let settings = Settings {
        rise_filter_s: 300,
        ..with_stop()
    };
    let mut u = Unit::charging(settings, 0);
    u.settle(&[(GridPower, 5_320)]);
    u.run(61_000);
    assert_eq!(u.cap(), Some(0));
    u.live(GridPower, 5_320);
    u.run_with(6_000, |u| assert_eq!(u.cap(), Some(0)));
    u.live(GridPower, 5_320);
    assert_eq!(u.state(), CapState::Fresh { value_ma: 16_000 });
}

/// INV5b.
#[test]
fn scenario_load_drops_after_a_below_minimum_pause() {
    for rise_filter_s in [0, 60, 300, 900] {
        let mut u = Unit::charging(with_filter(rise_filter_s), 0);
        u.settle(&[(GridPower, 8_080)]);
        assert_eq!(u.cap(), Some(4_000));
        u.live(GridPower, 6_240);
        assert_eq!(u.cap(), Some(12_000));
    }
}

#[test]
fn scenario_rise_after_the_restart() {
    let mut u = Unit::charging(with_filter(60), 0);
    u.settle(&[(GridPower, 8_080)]);
    u.live(GridPower, 6_240);
    let end_of_stop = u.now;
    u.run(500);
    u.live(GridPower, 4_400);
    u.run_with(59_500, |u| assert_eq!(u.cap(), Some(12_000)));
    u.live(GridPower, 4_400);
    assert_eq!(u.cap(), Some(12_000));
    u.run_with(8_000, |u| assert_eq!(u.cap(), Some(12_000)));
    u.live(GridPower, 4_400);
    assert_eq!(u.now - end_of_stop, 68_000);
    assert_eq!(u.cap(), Some(20_000));
}

#[test]
fn during_the_dwell_the_cap_still_falls() {
    let mut u = Unit::charging(with_filter(60), 0);
    u.settle(&[(GridPower, 8_080)]);
    u.live(GridPower, 6_240);
    assert_eq!(u.cap(), Some(12_000));
    u.live(GridPower, 7_160);
    assert_eq!(u.cap(), Some(8_000));
}

#[test]
fn min_at_6_a_is_no_stop_and_rises_through_the_filter() {
    let mut u = Unit::charging(with_filter(60), 6_000);
    u.settle(&[(GridPower, 5_000)]);
    u.error(GridPower);
    assert_eq!(u.cap(), Some(6_000));
    u.run(1_000);
    u.live(GridPower, 5_000);
    u.run(5_000);
    u.live(GridPower, 5_000);
    assert_eq!(u.reason(), None);
    assert_eq!(
        rise(&mut u, &[(GridPower, 5_000, 10_000, 0)]),
        Some((70_000, 23_391))
    );
}

#[test]
fn a_change_of_the_filter_time_restarts_it() {
    let mut u = at_10_a(60);
    u.live(GridPower, 6_700);
    u.run(55_000);
    u.live(GridPower, 6_700);
    u.settings.rise_filter_s = 20;
    assert_eq!(
        rise(&mut u, &[(GridPower, 6_700, 1_000, 0)]),
        Some((22_000, 20_000))
    );
}

// ---- 3.9: retained readings, on the output only --------------------------------------------

#[test]
fn scenario_retained_high_load_at_boot() {
    let mut u = Unit::new(limits(9_000, 0), 0);
    // In the turn that reads it.
    u.retained(GridPower, 8_000);
    assert_eq!(u.state(), CapState::Stale { value_ma: 4_347 });
    assert_eq!(u.reason(), Some(Reason::WaitingReadings));
    let power = u.inputs()[0].unwrap();
    assert_eq!(power.status, InputStatus::Waiting);
    assert!(power.retained);
    assert_eq!(power.reading, Some((8_000_000, 0)));
}

#[test]
fn scenario_retained_low_load_at_boot() {
    let mut u = Unit::new(limits(9_000, 0), 0);
    u.retained(GridPower, 1_000);
    u.run_with(120_000, |u| {
        assert_eq!(u.state(), CapState::Stale { value_ma: 6_000 });
    });
    let power = u.inputs()[0].unwrap();
    assert_eq!(power.status, InputStatus::Waiting);
    assert_eq!((power.retained, power.reading), (false, None));
}

#[test]
fn scenario_retained_low_load_does_not_lift_a_stop() {
    let mut u = Unit::new(with_stop(), 0);
    u.run(5_000);
    u.retained(GridPower, 500);
    u.run_with(120_000, |u| assert_eq!(u.cap(), Some(0)));
}

#[test]
fn scenario_retained_stop_does_not_reset_the_rise_filter() {
    let mut u = at_10_a(300);
    u.live(GridPower, 6_700);
    u.run(10_000);
    assert_eq!(u.cap(), Some(10_000));
    // 12,300 W with 10 A: no room, the charge pauses.
    u.retained(GridPower, 12_300);
    assert_eq!(u.cap(), Some(0));
    u.commanded_ma = 0;
    u.meter_ma = Some(0);
    u.run_with(50_000, |u| assert_eq!(u.cap(), Some(0)));
    // The house alone, without the vehicle: 20,000 mA again.
    u.live(GridPower, 4_400);
    assert_eq!(u.cap(), Some(10_000));
}

#[test]
fn scenario_retained_power_mixed_with_live_currents() {
    let mut u = Unit::new(limits(9_000, 40_000), 0);
    u.retained(GridPower, 8_000);
    u.live(GridCurrentL1, 20_000);
    u.run(5_000);
    u.live(GridCurrentL1, 20_000);
    let [power, l1, ..] = u.inputs();
    assert_eq!(power.map(|i| i.status), Some(InputStatus::Waiting));
    assert_eq!(l1.map(|i| i.status), Some(InputStatus::Live));
    assert_eq!(u.state(), CapState::Stale { value_ma: 4_347 });
}

#[test]
fn scenario_retained_current_after_a_reconnect_while_charging() {
    let mut u = Unit::charging(limits(0, 40_000), 32_000);
    u.settle(&[(GridCurrentL1, 36_000)]);
    assert_eq!(u.cap(), Some(36_000));
    u.retained(GridCurrentL1, 36_000);
    u.run_with(20_000, |u| assert_eq!(u.cap(), Some(36_000)));
}

/// INV2b: no retained value ends a fallback, a pause or a wait.
#[test]
fn a_retained_reading_never_raises_the_cap() {
    let mut u = Unit::charging(with_filter(0), 0);
    u.settle(&[(GridPower, 8_310)]);
    assert_eq!(u.cap(), Some(3_000));
    for at in 0..20 {
        u.cells[GridPower.index()] = Some(RawReading::retained(Ok(at * 100_000), u.now));
        u.run_with(1_000, |u| assert_eq!(u.cap(), Some(3_000)));
    }
}
