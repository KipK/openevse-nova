//! Spec `local-api` scenarios of the state additions A1–A4 (change `m1-web-ui`, task 2.1):
//! the charger state carries the charging time, the lifetime energy, vehicle presence and every
//! cap. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{config, normal, ChargerHarness};
use evse_core::charger::{ChargerConfig, ChargerState, LinkStatus, MIN_LIMIT_MA};
use evse_core::constraints::{CapSource, CapState};
use link_support::{FakeController, Override};
use proptest::prelude::*;
use rapi::link::Health;

/// F-I1: the minimum of the caps present is the permitted current.
fn assert_caps_agree(s: &ChargerState) {
    let min = s.caps.iter().filter_map(|c| c.state.value_ma()).min();
    assert_eq!(min, Some(s.permitted_ma), "{:?}", s.caps);
    for (cap, source) in s.caps.iter().zip(CapSource::ALL) {
        assert_eq!(cap.source, source);
    }
}

fn cap(s: &ChargerState, source: CapSource) -> Option<u32> {
    s.caps
        .iter()
        .find(|c| c.source == source)
        .and_then(|c| c.state.value_ma())
}

fn cut_the_link(h: &mut ChargerHarness) {
    h.ctl.mute = true;
    h.advance_until(30_000, |h| h.health() == Health::Down);
}

#[test]
fn scenario_charging_for_1_h_42() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    h.ctl.elapsed_s = 6120;
    h.advance(6000);
    let t = h.ch.state(h.now).charge_time_s.expect("charge time");
    assert_eq!(t.value, 6120);
    assert!(!t.stale);
    assert!(h.now - t.observed_at_ms <= 6000);
}

#[test]
fn scenario_lifetime_energy_reading() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    h.ctl.override_next("GU", Override::Ok("3600 1235000"));
    h.advance_until(30_000, |h| h.ctl.pending_overrides() == 0);
    let e = h.ch.state(h.now).lifetime_energy_wh.expect("lifetime");
    assert_eq!(e.value, 1_235_000);
    assert!(!e.stale);
}

#[test]
fn scenario_link_down() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    h.ctl.elapsed_s = 6120;
    h.advance(10_000);
    let before = h.ch.state(h.now);
    assert_eq!(before.charge_time_s.map(|t| t.value), Some(6120));
    cut_the_link(&mut h);
    let s = h.ch.state(h.now);
    assert_eq!(s.link, LinkStatus::Down);
    let t = s.charge_time_s.expect("kept");
    assert_eq!(t.value, 6120);
    assert!(t.stale);
    assert!(s.lifetime_energy_wh.expect("kept").stale);
    assert_eq!(s.vehicle_connected, None);
}

#[test]
fn scenario_paused_with_a_vehicle_plugged() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    // Sleeping (0xFE) with the EV-connected flag, on a fresh `$GS` reading.
    h.ctl.override_next("GS", Override::Ok("fe 100 01 0100"));
    h.advance_until(10_000, |h| h.ctl.pending_overrides() == 0);
    // The override took: the snapshot holds the sleeping state, so the `Some(true)` below comes
    // from the flag and not from the charging fixture's state C.
    assert_eq!(h.ch.link().snapshot().state.map(|o| o.value), Some(0xFE));
    assert_eq!(h.ch.state(h.now).vehicle_connected, Some(true));
    // The same state without the flag: no vehicle.
    h.ctl.override_next("GS", Override::Ok("fe 100 01 0000"));
    h.advance_until(10_000, |h| h.ctl.pending_overrides() == 0);
    assert_eq!(h.ch.state(h.now).vehicle_connected, Some(false));
}

#[test]
fn scenario_vehicle_in_state_b_or_c() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    assert_eq!(h.ch.state(h.now).vehicle_connected, Some(true));
    let mut idle = ChargerHarness::started(FakeController::idle_v9(), 16_000);
    assert_eq!(idle.ch.state(idle.now).vehicle_connected, Some(false));
    idle.ctl.override_next("GS", Override::Ok("02 0 01 0000"));
    idle.advance_until(10_000, |h| h.ctl.pending_overrides() == 0);
    assert_eq!(idle.ch.state(idle.now).vehicle_connected, Some(true));
    // A fault state tells nothing about the cable.
    idle.ctl.override_next("GS", Override::Ok("06 0 01 0000"));
    idle.advance_until(10_000, |h| h.ctl.pending_overrides() == 0);
    assert_eq!(idle.ch.state(idle.now).vehicle_connected, None);
    h.advance(1);
}

#[test]
fn scenario_unknown() {
    // Before any reading.
    let h = ChargerHarness::new(config(), normal(16_000), FakeController::charging_v9());
    assert_eq!(h.ch.state(0).vehicle_connected, None);
    // Link down.
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    assert_eq!(h.ch.state(h.now).vehicle_connected, Some(true));
    cut_the_link(&mut h);
    assert_eq!(h.ch.state(h.now).vehicle_connected, None);
}

#[test]
fn scenario_stale_readings_are_not_a_vehicle() {
    // The link may still be up while the readings are older than the state maximum age.
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    let at = h.ch.link().snapshot().state.expect("state").observed_at_ms;
    assert_eq!(h.ch.state(at + 15_000).vehicle_connected, Some(true));
    assert_eq!(h.ch.state(at + 15_001).vehicle_connected, None);
    h.advance(1);
}

#[test]
fn scenario_the_vehicle_flag_carries_the_bound_of_its_readings() {
    // A reader that serves a state later re-checks the bound: it is the older of the state and
    // vflags readings plus the state maximum age, present exactly with a known flag.
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    let snap = h.ch.link().snapshot().clone();
    let oldest = snap
        .state
        .expect("state")
        .observed_at_ms
        .min(snap.vflags.expect("vflags").observed_at_ms);
    let s = h.ch.state(h.now);
    assert_eq!(s.vehicle_connected, Some(true));
    assert_eq!(s.vehicle_fresh_until_ms, Some(oldest + 15_000));
    // The bound is the last instant at which the charger itself still says `Some`.
    assert_eq!(h.ch.state(oldest + 15_000).vehicle_connected, Some(true));
    assert_eq!(h.ch.state(oldest + 15_001).vehicle_connected, None);
    assert_eq!(h.ch.state(oldest + 15_001).vehicle_fresh_until_ms, None);
    cut_the_link(&mut h);
    assert_eq!(h.ch.state(h.now).vehicle_fresh_until_ms, None);
}

#[test]
fn scenario_cable_below_the_user_limit() {
    let mut ctl = FakeController::idle_v9();
    ctl.pp_cable_a = Some(13);
    ctl.ge_flags |= 0x0040; // PP auto-ampacity active
    ctl.at_events = true;
    let mut h = ChargerHarness::new(ChargerConfig::new(32_000), normal(16_000), ctl);
    h.start();
    h.advance(36_000);
    h.ctl.awake_state = 0x03;
    h.ctl.state = 0x03;
    let at = h.ctl.at_line();
    h.inject(&at);
    h.advance(10_000);
    let s = h.ch.state(h.now);
    assert_eq!(cap(&s, CapSource::Cable), Some(13_000));
    assert_eq!(cap(&s, CapSource::User), Some(16_000));
    assert_eq!(cap(&s, CapSource::Installer), Some(32_000));
    assert_eq!(cap(&s, CapSource::CommsLoss), None);
    assert_eq!(s.permitted_ma, 13_000);
    assert_caps_agree(&s);
}

#[test]
fn scenario_comms_loss_cap_is_listed() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    cut_the_link(&mut h);
    let s = h.ch.state(h.now);
    assert!(matches!(
        s.caps[0].state,
        CapState::Fresh { value_ma } if value_ma == evse_core::constraints::COMMS_LOSS_CAP_MA
    ));
    assert_caps_agree(&s);
}

#[test]
fn state_additions_queue_no_rapi_command() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    h.advance(120_000);
    let mut names: Vec<&str> = h
        .sent
        .iter()
        .map(|s| s.body.split(' ').next().unwrap_or(""))
        .collect();
    names.sort_unstable();
    names.dedup();
    // Every command already polled or sent before this change; reading the new fields adds none.
    let known = [
        "FF", "GC", "GE", "GG", "GP", "GS", "GU", "GV", "GY", "SC", "SV", "SY",
    ];
    for name in &names {
        assert!(known.contains(name), "unexpected command {name}: {names:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// `scenario_caps_agree_with_the_permitted_current` (F-I1): any user limit, installer
    /// maximum and cable rating, with the link up or cut.
    #[test]
    fn scenario_caps_agree_with_the_permitted_current(
        installer_a in 0u32..=80,
        user_ma in MIN_LIMIT_MA..=80_000u32,
        cable_a in proptest::option::of(6u8..=80),
        cut in any::<bool>(),
        run_s in 0u64..90,
    ) {
        let mut ctl = FakeController::idle_v9();
        ctl.pp_cable_a = cable_a;
        if cable_a.is_some() {
            ctl.ge_flags |= 0x0040;
        }
        ctl.at_events = true;
        let mut h = ChargerHarness::new(ChargerConfig::new(installer_a * 1000), normal(user_ma), ctl);
        h.start();
        h.advance(run_s * 1000);
        h.ctl.awake_state = 0x03;
        h.ctl.state = 0x03;
        let at = h.ctl.at_line();
        h.inject(&at);
        h.advance(5000);
        assert_caps_agree(&h.ch.state(h.now));
        if cut {
            cut_the_link(&mut h);
            assert_caps_agree(&h.ch.state(h.now));
        }
    }
}
