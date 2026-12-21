//! Spec `energy-meter` scenarios of core 1 (change `m2-phases-energy-meter`, tasks 1.1–1.3):
//! the counters (power, energy, charge time) and the debounced presence the charger publishes,
//! and the resolver's independence from them. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{config, normal, ChargerHarness};
use evse_core::charger::{ChargerConfig, Command, EnergyCounters, Mode};
use evse_core::measurement::RawReading;
use link_support::{FakeController, Override};
use proptest::prelude::*;
use rapi::link::Health;

/// A charging controller at `amps`, three-phase or not, the link synced and the readings
/// settled.
fn charging(amps: u32, phases: u8) -> ChargerHarness {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), amps * 1000);
    h.set_installer(32_000, phases);
    h.advance(12_000);
    h
}

fn counters(h: &ChargerHarness) -> EnergyCounters {
    h.ch.state(h.now).energy
}

fn meter_at(h: &ChargerHarness) -> u64 {
    h.ch.link()
        .snapshot()
        .meter
        .expect("a $GG reading")
        .observed_at_ms
}

/// Run until a new `$GG` reading was observed; its counters and observation time.
fn next_reading(h: &mut ChargerHarness) -> (EnergyCounters, u64) {
    let seen = meter_at(h);
    h.advance_until(5000, |h| meter_at(h) != seen);
    (counters(h), meter_at(h))
}

fn cut_the_link(h: &mut ChargerHarness) {
    h.ctl.mute = true;
    h.advance_until(30_000, |h| h.health() == Health::Down);
}

fn restore_the_link(h: &mut ChargerHarness) {
    h.ctl.mute = false;
    h.advance_until(60_000, |h| h.health() == Health::Up);
}

/// The controller reports `state` (and `$AT`s it) at once.
fn controller_reports(h: &mut ChargerHarness, state: u8) {
    h.ctl.state = state;
    if matches!(state, 0x01..=0x03) {
        h.ctl.awake_state = state;
    }
    let at = h.ctl.at_line();
    h.inject(&at);
}

/// One more status reading, a second later.
fn another_reading(h: &mut ChargerHarness) {
    h.advance(1000);
    let at = h.ctl.at_line();
    h.inject(&at);
}

const WH_NJ: u64 = 3_600_000_000_000;

// ---- power -------------------------------------------------------------------------------

#[test]
fn scenario_three_phase_charge() {
    let h = charging(16, 3);
    let p = h.ch.state(h.now).power_w.expect("power");
    assert_eq!(p.value, 11_040);
    assert!(!p.stale);
}

#[test]
fn scenario_single_phase_charge() {
    let h = charging(16, 1);
    assert_eq!(h.ch.state(h.now).power_w.map(|p| p.value), Some(3_680));
}

#[test]
fn scenario_stale_current() {
    let mut h = charging(16, 1);
    cut_the_link(&mut h);
    let s = h.ch.state(h.now);
    let (p, i) = (
        s.power_w.expect("kept"),
        s.measured_current_ma.expect("kept"),
    );
    assert!(p.stale && i.stale);
    assert_eq!(
        p.observed_at_ms, i.observed_at_ms,
        "same age as its current"
    );
}

#[test]
fn scenario_implausible_current() {
    let mut h = charging(16, 1);
    let (before, _) = next_reading(&mut h);
    h.ctl.override_next("GG", Override::Ok("2147483647 229999"));
    let (after, _) = next_reading(&mut h);
    assert_eq!(h.ch.state(h.now).power_w, None);
    assert_eq!(
        after.energy_nj, before.energy_nj,
        "no energy for that reading"
    );
    assert!(after.charge_ms > before.charge_ms, "the time count goes on");
}

#[test]
fn scenario_current_unavailable() {
    let mut h = charging(16, 1);
    // The readings before the bad one are counted; take the counters right after a good one.
    let (before, _) = next_reading(&mut h);
    h.ctl.override_next("GG", Override::Ok("-1 229999"));
    let (after, _) = next_reading(&mut h);
    assert_eq!(h.ch.state(h.now).power_w, None);
    assert_eq!(
        after.energy_nj, before.energy_nj,
        "no energy for that reading"
    );
    assert!(
        after.charge_ms > before.charge_ms,
        "but the time count goes on"
    );
    let (next, _) = next_reading(&mut h);
    assert!(next.energy_nj > after.energy_nj);
}

#[test]
fn scenario_one_hour_at_16_a_single_phase() {
    let mut h = charging(16, 1);
    let (a, at_a) = next_reading(&mut h);
    h.advance(3_599_000);
    let (b, at_b) = next_reading(&mut h);
    let ms = b.charge_ms - a.charge_ms;
    assert_eq!(
        ms,
        at_b - at_a,
        "every interval counted, none above 3000 ms"
    );
    assert_eq!(
        b.energy_nj - a.energy_nj,
        3_680_000_000 * ms,
        "230 V x 16 A x 1 phase"
    );
    let wh = (b.energy_nj - a.energy_nj) / WH_NJ;
    assert!((3679..=3681).contains(&wh), "{wh} Wh in {ms} ms");
    assert!((3_599_000..=3_601_000).contains(&ms));
}

/// A live voltage reading received now (tests build readings, `src/` never does).
fn volts(h: &mut ChargerHarness, mv: i32) {
    let now = h.now;
    h.ch.observe_grid_voltage(0, Some(RawReading::live(Ok(mv), now)));
}

#[test]
fn scenario_measured_voltage() {
    let mut h = charging(16, 1);
    volts(&mut h, 240_000);
    h.advance(2000);
    let s = h.ch.state(h.now);
    assert_eq!(s.voltage.value_mv, 240_000);
    assert_eq!(s.power_w.map(|p| p.value), Some(3840));
}

#[test]
fn scenario_voltage_changes_during_a_charge() {
    let mut h = charging(16, 1);
    let (a, _) = next_reading(&mut h);
    h.advance(1_799_000);
    let (b, _) = next_reading(&mut h);
    volts(&mut h, 240_000);
    h.advance(1_799_000);
    let (c, _) = next_reading(&mut h);
    let first = (b.energy_nj - a.energy_nj) as f64 / WH_NJ as f64;
    let second = (c.energy_nj - b.energy_nj) as f64 / WH_NJ as f64;
    // 230 V then 240 V at 16 A for the counted time of each half hour.
    let expect = |ms: u64, v: f64| v * 16.0 * ms as f64 / 3_600_000.0;
    assert!((first - expect(b.charge_ms - a.charge_ms, 230.0)).abs() < 0.01);
    assert!((second - expect(c.charge_ms - b.charge_ms, 240.0)).abs() < 0.01);
    let total = (first + second).round() as i64;
    assert!((3759..=3761).contains(&total), "{first} + {second} Wh");
}

#[test]
fn scenario_one_hour_at_16_a_three_phase() {
    let mut h = charging(16, 3);
    let (a, _) = next_reading(&mut h);
    h.advance(3_599_000);
    let (b, _) = next_reading(&mut h);
    assert_eq!(
        b.energy_nj - a.energy_nj,
        3 * 3_680_000_000 * (b.charge_ms - a.charge_ms)
    );
}

#[test]
fn scenario_link_lost_for_60_s() {
    let mut h = charging(16, 1);
    h.ctl.mute = true;
    h.advance(60_000);
    assert_eq!(h.health(), Health::Down);
    let down = counters(&h);
    restore_the_link(&mut h);
    let up = counters(&h);
    assert_eq!(
        (up.energy_nj, up.charge_ms),
        (down.energy_nj, down.charge_ms),
        "nothing for the 60000 ms gap"
    );
    let (first, _) = next_reading(&mut h);
    let (second, _) = next_reading(&mut h);
    // The first reading after the resync only sets the baseline: two readings later at most
    // two steps of 1000 ms are in, and no part of the 60000 ms.
    assert!(
        second.charge_ms - down.charge_ms <= 2000,
        "{second:?} {down:?}"
    );
    assert!((1..=3000).contains(&(second.charge_ms - first.charge_ms)));
    assert!(second.energy_nj > first.energy_nj);
}

#[test]
fn scenario_paused() {
    let mut h = charging(16, 1);
    h.command(Command::Pause).expect("pause");
    h.advance_until(30_000, |h| h.ctl.state == 0xFE);
    h.advance(10_000);
    let a = counters(&h);
    h.advance(60_000);
    let b = counters(&h);
    assert_eq!((a.energy_nj, a.charge_ms), (b.energy_nj, b.charge_ms));
}

#[test]
fn scenario_charge_with_a_pause() {
    let mut h = charging(16, 1);
    let (a, at_a) = next_reading(&mut h);
    h.advance(1_800_000);
    h.command(Command::Pause).expect("pause");
    h.advance(600_000);
    h.command(Command::Resume).expect("resume");
    h.advance_until(120_000, |h| h.ctl.state == 0x03);
    h.advance(1_200_000);
    let (b, at_b) = next_reading(&mut h);
    let truth_ms = time_in_state(&h, 0x03, at_a, at_b);
    let counted_ms = b.charge_ms - a.charge_ms;
    assert!(
        counted_ms.abs_diff(truth_ms) <= 5000,
        "counted {counted_ms} ms, the controller charged {truth_ms} ms"
    );
    assert!(truth_ms > 2_900_000, "the scenario's 3000 s: {truth_ms}");
}

/// Ground truth: how long the fake controller was in `state` within `[from_ms, to_ms]`.
fn time_in_state(h: &ChargerHarness, state: u8, from_ms: u64, to_ms: u64) -> u64 {
    let mut at = from_ms;
    let mut current = h
        .ctl
        .transitions
        .iter()
        .rev()
        .find(|t| t.at_ms <= from_ms)
        .map_or(state, |t| t.to);
    let mut total = 0;
    for t in h
        .ctl
        .transitions
        .iter()
        .filter(|t| t.at_ms > from_ms && t.at_ms < to_ms)
    {
        if current == state {
            total += t.at_ms - at;
        }
        at = t.at_ms;
        current = t.to;
    }
    if current == state {
        total += to_ms - at;
    }
    total
}

// ---- presence ----------------------------------------------------------------------------

fn presence(h: &ChargerHarness) -> Option<bool> {
    counters(h).presence
}

/// Plugged in and charging, presence read.
fn plugged() -> ChargerHarness {
    let h = charging(16, 1);
    assert_eq!(presence(&h), Some(true));
    assert!(counters(&h).settled);
    h
}

#[test]
fn scenario_first_presence_is_not_a_plug_in() {
    let h = plugged();
    let c = counters(&h);
    assert_eq!((c.plug_ins, c.at_plug_in), (0, None));
}

#[test]
fn scenario_unplug_then_plug_in() {
    let mut h = plugged();
    controller_reports(&mut h, 0x01);
    assert_eq!(presence(&h), Some(true), "one reading is not enough");
    assert!(!counters(&h).settled);
    another_reading(&mut h);
    assert_eq!(presence(&h), Some(false));
    assert!(counters(&h).settled);
    assert_eq!(counters(&h).plug_ins, 0, "an unplug is not a plug-in");
    h.advance(10_000);
    controller_reports(&mut h, 0x02);
    let c = counters(&h);
    assert_eq!((c.presence, c.plug_ins), (Some(true), 1));
    assert_eq!(c.at_plug_in, Some((c.energy_nj, c.charge_ms)));
    assert!(c.settled);
}

#[test]
fn scenario_one_reading_without_a_vehicle() {
    let mut h = plugged();
    controller_reports(&mut h, 0x01);
    controller_reports(&mut h, 0x02);
    h.advance(1000);
    another_reading(&mut h);
    let c = counters(&h);
    assert_eq!((c.presence, c.plug_ins), (Some(true), 0));
    assert!(c.settled);
    // The pending unplug was cleared: one more reading without does not close it.
    controller_reports(&mut h, 0x01);
    assert_eq!(presence(&h), Some(true));
}

#[test]
fn scenario_boot_locked_controller_without_the_ev_flag() {
    let mut h = plugged();
    h.ctl.boot_locked = true;
    h.ctl.state = 0xFE;
    for _ in 0..4 {
        let at = h.ctl.at_line();
        h.inject(&at);
        h.advance(1000);
    }
    let c = counters(&h);
    assert_eq!(c.presence, Some(true), "neither a plug-in nor an unplug");
    assert!(!c.settled);
    assert_eq!(c.plug_ins, 0);
}

#[test]
fn scenario_unplugged_during_a_link_loss() {
    let mut h = plugged();
    cut_the_link(&mut h);
    h.ctl.state = 0x01;
    h.ctl.awake_state = 0x01;
    assert_eq!(presence(&h), Some(true), "kept across the loss");
    assert!(!counters(&h).settled);
    restore_the_link(&mut h);
    assert_eq!(
        presence(&h),
        Some(true),
        "the resync's own readings do not count"
    );
    // First post-resync reading: a pending unplug, nothing more.
    let seen = h.ch.link().snapshot().state.map(|o| o.observed_at_ms);
    h.advance_until(10_000, |h| {
        h.ch.link().snapshot().state.map(|o| o.observed_at_ms) != seen
    });
    assert_eq!(presence(&h), Some(true));
    assert!(!counters(&h).settled);
    // The second one closes it.
    another_reading(&mut h);
    assert_eq!(presence(&h), Some(false));
    assert_eq!(counters(&h).plug_ins, 0);
}

/// Core 1's half of "Power cut restarts Nova and the controller together": the first reading
/// of the new run shows 0xFE without the EV flag, the next one the vehicle.
#[test]
fn scenario_power_cut_restarts_nova_and_the_controller_together() {
    let mut h = plugged();
    h.ctl.state = 0xFE;
    h.restart_nova(normal(16_000));
    h.advance_until(30_000, |h| h.health() == Health::Up);
    assert_eq!(presence(&h), None, "nothing read since the start");
    let at = h.ctl.at_line();
    h.inject(&at);
    assert_eq!(
        presence(&h),
        None,
        "one reading without a vehicle is only pending"
    );
    controller_reports(&mut h, 0x03);
    let c = counters(&h);
    assert_eq!(
        (c.presence, c.plug_ins, c.at_plug_in),
        (Some(true), 0, None)
    );
    assert!(c.settled);
}

#[test]
fn scenario_fault_during_a_session() {
    let mut h = plugged();
    controller_reports(&mut h, 0x04);
    another_reading(&mut h);
    another_reading(&mut h);
    assert_eq!(
        presence(&h),
        Some(true),
        "a fault reading gives no presence"
    );
    assert!(!counters(&h).settled);
    controller_reports(&mut h, 0x03);
    assert!(counters(&h).settled);
    assert_eq!(counters(&h).plug_ins, 0);
}

#[test]
fn scenario_controller_reboot_with_the_vehicle_plugged() {
    let mut h = plugged();
    let before = counters(&h);
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    // Boot-locked in state 0x00 until Nova's `$SB`: the readings carry no presence.
    h.advance_until(30_000, |h| h.health() == Health::Up);
    h.advance(10_000);
    assert_eq!(h.ctl.state, 0x00);
    let c = counters(&h);
    assert_eq!((c.presence, c.plug_ins), (Some(true), 0));
    assert!(!c.settled);
    assert_eq!(c.energy_nj, before.energy_nj, "not charging while locked");
    h.advance_until(120_000, |h| h.ctl.state == 0x03);
    h.advance(10_000);
    let c = counters(&h);
    assert_eq!((c.presence, c.plug_ins), (Some(true), 0));
    assert!(c.settled);
    assert!(
        c.energy_nj > before.energy_nj,
        "counting resumes after the reboot"
    );
}

#[test]
fn scenario_pending_unplug_is_dropped_with_the_generation() {
    let mut h = plugged();
    controller_reports(&mut h, 0x01);
    // The controller reboots to state A (no boot lock): its first post-resync reading shows
    // no vehicle too, but readings of two boots never combine.
    h.ctl.boot_lock_enabled = false;
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.advance_until(30_000, |h| h.health() == Health::Up);
    let seen = h.ch.link().snapshot().state.map(|o| o.observed_at_ms);
    h.advance_until(10_000, |h| {
        h.ch.link().snapshot().state.map(|o| o.observed_at_ms) != seen
    });
    assert_eq!(
        presence(&h),
        Some(true),
        "one reading per boot never closes"
    );
    assert!(!counters(&h).settled);
    another_reading(&mut h);
    assert_eq!(
        presence(&h),
        Some(false),
        "the second reading of this boot does"
    );
}

// ---- the resolver does not depend on any of it (task 1.3) --------------------------------

#[derive(Clone, Debug)]
enum Op {
    Advance(u16),
    Permanent(u32),
    InstallerMax(u32),
    Off(bool),
    Pause,
    Resume,
    Unplug(bool),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (1u16..8000).prop_map(Op::Advance),
        (6000u32..=32_000).prop_map(Op::Permanent),
        (0u32..=40_000).prop_map(Op::InstallerMax),
        any::<bool>().prop_map(Op::Off),
        Just(Op::Pause),
        Just(Op::Resume),
        any::<bool>().prop_map(Op::Unplug),
    ]
}

fn harness(phases: u8, voltage_mv: u32) -> ChargerHarness {
    let mut cfg: ChargerConfig = config();
    cfg.link.voltage_mv = voltage_mv;
    cfg.installer_phases = phases;
    let mut ctl = FakeController::charging_v9();
    ctl.voltage_mv = voltage_mv;
    let mut h = ChargerHarness::new(cfg, normal(16_000), ctl);
    h.start();
    h.advance(5000);
    h
}

fn apply(h: &mut ChargerHarness, op: &Op) {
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
        Op::Unplug(unplugged) => controller_reports(h, if *unplugged { 0x01 } else { 0x03 }),
    }
}

proptest! {
    /// What Nova asks of the controller and the caps behind it never depend on the phase
    /// count, the voltage or the counters (which differ between the two runs).
    #[test]
    fn resolver_output_is_independent_of_phases_voltage_and_counters(
        ops in proptest::collection::vec(op(), 1..40),
        voltage_mv in 100_000u32..=260_000,
    ) {
        let mut one = harness(1, 230_000);
        let mut three = harness(3, voltage_mv);
        // The link voltage check compares against the voltage, so both runs use their own.
        for op in &ops {
            apply(&mut one, op);
            apply(&mut three, op);
            let (a, b) = (one.ch.state(one.now), three.ch.state(three.now));
            prop_assert_eq!(a.permitted_ma, b.permitted_ma);
            prop_assert_eq!(a.binding, b.binding);
            prop_assert_eq!(a.caps, b.caps);
            prop_assert_eq!(a.closed, b.closed);
            prop_assert_eq!(a.requested, b.requested);
            prop_assert_eq!(a.status, b.status);
        }
    }
}

// ---- the cap and the freshness of the status (core 1 half of D2) -------------------------

#[test]
fn scenario_a_gap_above_3000_ms_is_capped() {
    let mut h = charging(16, 1);
    let (mut prev, mut prev_at) = next_reading(&mut h);
    // Two `$GG` lost: the link stays up, the readings are about 3 s apart or more.
    for _ in 0..2 {
        h.ctl.override_next("GG", Override::Mute);
    }
    let mut capped = false;
    for _ in 0..6 {
        let (c, at) = next_reading(&mut h);
        assert_eq!(h.health(), Health::Up);
        if at - prev_at > 3000 {
            assert_eq!(
                c.charge_ms - prev.charge_ms,
                3000,
                "{} ms gap",
                at - prev_at
            );
            assert_eq!(c.energy_nj - prev.energy_nj, 3_680_000_000 * 3000);
            capped = true;
        }
        (prev, prev_at) = (c, at);
    }
    assert!(capped, "no gap above 3000 ms was produced");
}

#[test]
fn scenario_nothing_counts_on_a_status_older_than_its_maximum_age() {
    let mut h = charging(16, 1);
    next_reading(&mut h);
    // `$GS` keeps failing while `$GG` answers; the link stays up.
    for _ in 0..8 {
        h.ctl.override_next("GS", Override::Mute);
    }
    let state_at = h.ch.link().snapshot().state.expect("state").observed_at_ms;
    h.advance_until(60_000, |h| h.now - state_at > 16_000);
    assert_eq!(h.health(), Health::Up);
    let a = counters(&h);
    assert!(h.ch.link().snapshot().state.expect("state").observed_at_ms == state_at);
    let (b, _) = next_reading(&mut h);
    let (c, _) = next_reading(&mut h);
    assert_eq!(
        (a.energy_nj, a.charge_ms),
        (c.energy_nj, c.charge_ms),
        "{a:?} {b:?} {c:?}"
    );
}

/// Core 1 stamps each reading with its observation time (the older of state and vflags), so
/// core 0 can refuse an import on a reading taken before the `$GU` answer (D7).
#[test]
fn a_reading_carries_its_observation_time() {
    let mut h = charging(16, 1);
    let since = h.now;
    h.advance_until(5000, |h| {
        counters(h).reading_at_ms.is_some_and(|at| at > since)
    });
    let snap = h.ch.link().snapshot();
    let state_at = snap.state.expect("a state reading").observed_at_ms;
    let vflags_at = snap.vflags.expect("a vflags reading").observed_at_ms;
    let at = counters(&h).reading_at_ms.expect("a reading");
    assert_eq!(at, state_at.min(vflags_at));
    assert!(at <= h.now);
}
