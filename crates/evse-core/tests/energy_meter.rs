//! Spec `energy-meter` scenarios of core 0's meter (change `m2-phases-energy-meter`, tasks 1.4
//! and 1.5): restore, deltas from core 1's counters, sessions from plug-ins and the debounced
//! presence, reset and import. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::ChargerHarness;
use evse_core::charger::EnergyCounters;
use evse_core::energy::{ClosedSession, Meter, Observation, Saved, StageError, NJ_PER_MWH};
use link_support::FakeController;
use proptest::prelude::*;

const NJ_WH: u64 = 3_600_000_000_000;
/// 230 V × 16 A single-phase, µW.
const P16_UW: u64 = 230_000 * 16_000;
/// Highest power core 1 can count, µW.
const P_MAX_UW: u64 = 480_000 * 80_000 * 3;

/// Core 1 as the meter sees it: the counters and the D3 debounce, on a virtual clock.
#[derive(Clone, Debug, Default)]
struct Core1 {
    c: EnergyCounters,
    now: u64,
    pending_unplug: bool,
}

impl Core1 {
    /// `ms` of charging at `power_uw`, counted in steps of at most 3000 ms (D2).
    fn charge(&mut self, ms: u64, power_uw: u64) {
        let mut left = ms;
        while left > 0 {
            let dt = left.min(1000);
            self.now += dt;
            self.c.charge_ms = self.c.charge_ms.wrapping_add(dt);
            self.c.energy_nj = self.c.energy_nj.wrapping_add(power_uw * dt);
            left -= dt;
        }
    }

    fn idle(&mut self, ms: u64) {
        self.now += ms;
    }

    /// One post-resync status reading: `None` for a boot reading (state 0x00 or 0x4000).
    fn reading(&mut self, raw: Option<bool>) {
        self.now += 1;
        let c = &mut self.c;
        c.reading_at_ms = Some(self.now);
        let Some(raw) = raw else {
            c.settled = false;
            return;
        };
        if raw {
            if c.presence == Some(false) {
                c.plug_ins = c.plug_ins.wrapping_add(1);
                c.at_plug_in = Some((c.energy_nj, c.charge_ms));
            }
            c.presence = Some(true);
            self.pending_unplug = false;
        } else if c.presence == Some(false) {
            self.pending_unplug = false;
        } else if !self.pending_unplug {
            self.pending_unplug = true;
        } else {
            c.presence = Some(false);
            self.pending_unplug = false;
        }
        c.settled = c.presence == Some(raw) && !self.pending_unplug;
    }

    fn plug_in(&mut self) {
        self.reading(Some(true));
    }

    fn unplug(&mut self) {
        self.reading(Some(false));
        self.reading(Some(false));
    }

    fn observe(&self, m: &mut Meter) -> Observation {
        self.observe_at(m, None)
    }

    fn observe_at(&self, m: &mut Meter, utc_s: Option<u32>) -> Observation {
        m.observe(self.now, &self.c, utc_s)
    }
}

/// What a save stores now; nothing may be staged.
fn rec(m: &Meter) -> Saved {
    m.save_record().expect("nothing staged")
}

fn saved(total_wh: u64, session_wh: u64, session_open: bool) -> Saved {
    Saved {
        total_mwh: total_wh * 1000,
        session_mwh: session_wh * 1000,
        session_time_s: 3600,
        session_open,
        importable: false,
        session_started_at_s: 0,
    }
}

/// A meter restored from `s` with a vehicle seen plugged by core 1 since boot.
fn plugged(s: Saved) -> (Meter, Core1) {
    let mut m = Meter::restore(s);
    let mut c1 = Core1::default();
    c1.plug_in();
    assert!(!c1.observe(&mut m).closed.is_some());
    (m, c1)
}

#[test]
fn scenario_one_hour_at_16_a_single_phase_through_the_meter() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    h.set_installer(32_000, 1);
    let mut m = Meter::default();
    let feed = |h: &mut ChargerHarness, m: &mut Meter, ms: u64| {
        for _ in 0..ms / 500 {
            h.advance(500);
            let _ = m.observe(h.now, &h.ch.state(h.now).energy, None);
        }
    };
    feed(&mut h, &mut m, 12_000);
    assert!(m.session_open(), "the vehicle seen at boot opens a session");
    let (total0, session0, time0) = (m.total_wh(), m.session_wh(), m.session_charge_time_s());
    feed(&mut h, &mut m, 3_600_000);
    let total = m.total_wh() - total0;
    let session = m.session_wh() - session0;
    assert!((3679..=3681).contains(&total), "total rose by {total} Wh");
    assert!(
        (3679..=3681).contains(&session),
        "session rose by {session} Wh"
    );
    let time = m.session_charge_time_s() - time0;
    assert!((3599..=3601).contains(&time), "{time} s");
}

#[test]
fn the_highest_voltage_current_and_phases_are_plausible() {
    let (mut m, mut c1) = plugged(saved(50_000, 0, true));
    let before = m.total_wh();
    // 480000 mV x 80000 mA x 3 phases over one 3000 ms step (the longest counted).
    c1.c.charge_ms += 3000;
    c1.c.energy_nj += P_MAX_UW * 3000;
    c1.now += 3000;
    let out = c1.observe(&mut m);
    assert!(!out.rebaselined, "inside the plausibility bound");
    assert_eq!(m.total_wh() - before, 96, "115.2 kW for 3 s");
}

#[test]
fn rounding_never_builds_up() {
    // 1 ms steps of 0.36 mWh each: a meter rounding every step to mWh would count nothing.
    let mut m = Meter::default();
    let mut c1 = Core1::default();
    for _ in 0..10_000 {
        c1.now += 1;
        c1.c.energy_nj += NJ_WH / 10_000;
        c1.c.charge_ms += 1;
        let _ = c1.observe(&mut m);
    }
    assert_eq!(m.total_wh(), 1);
    assert_eq!(rec(&m).total_mwh, 1000);
}

#[test]
fn scenario_nova_restarts_during_a_charge() {
    let mut m = Meter::restore(saved(50_000, 10_000, true));
    let mut c1 = Core1::default();
    // Energy before the first reading goes to the open saved session (D3).
    c1.charge(10_000, P16_UW);
    let _ = c1.observe(&mut m);
    c1.plug_in();
    c1.charge(3_600_000, P16_UW);
    let out = c1.observe(&mut m);
    assert!(!out.closed.is_some());
    let counted = c1.c.energy_nj / NJ_WH;
    assert_eq!(m.session_wh(), 10_000 + counted);
    assert_eq!(m.total_wh(), 50_000 + counted);
    assert!(m.session_open());
    assert_eq!(m.session_charge_time_s(), 3600 + 3610);
}

#[test]
fn scenario_unplugged_while_nova_was_down() {
    let mut m = Meter::restore(saved(50_000, 12_400, true));
    let mut c1 = Core1::default();
    c1.reading(Some(false));
    let out = c1.observe(&mut m);
    assert!(
        m.session_open() && !out.closed.is_some(),
        "one reading never closes"
    );
    c1.reading(Some(false));
    let out = c1.observe(&mut m);
    assert!(!m.session_open());
    assert!(out.closed.is_some() && m.dirty());
    assert_eq!(m.session_wh(), 12_400);
    assert_eq!(rec(&m).session_mwh, 12_400_000);
    assert_eq!(rec(&m).session_time_s, 3600);
}

#[test]
fn scenario_power_cut_restarts_nova_and_the_controller_together() {
    let mut m = Meter::restore(saved(50_000, 5_000, true));
    let mut c1 = Core1::default();
    // A boot reading (state 0x00 or 0x4000) gives no presence; a 0xFE one without the EV
    // flag gives one reading without a vehicle; the next one shows it.
    c1.reading(None);
    let _ = c1.observe(&mut m);
    c1.reading(Some(false));
    let _ = c1.observe(&mut m);
    c1.reading(Some(true));
    c1.charge(3_600_000, P16_UW);
    let out = c1.observe(&mut m);
    assert!(!out.closed.is_some());
    assert!(m.session_open());
    assert_eq!(m.session_wh(), 5_000 + c1.c.energy_nj / NJ_WH);
}

#[test]
fn scenario_plugged_in_while_nova_was_down() {
    let mut m = Meter::restore(saved(80_000, 12_400, false));
    let mut c1 = Core1::default();
    c1.charge(7200, P16_UW);
    let _ = c1.observe(&mut m);
    assert!(!m.session_open());
    assert_eq!(m.session_wh(), 12_400, "a closed session takes nothing");
    let before = c1.c.energy_nj;
    c1.plug_in();
    let _ = c1.observe(&mut m);
    assert!(m.session_open());
    assert_eq!((m.session_wh(), m.session_charge_time_s()), (0, 0));
    c1.charge(3_600_000, P16_UW);
    let _ = c1.observe(&mut m);
    assert_eq!(m.session_wh(), (c1.c.energy_nj - before) / NJ_WH);
    assert_eq!(m.total_wh(), 80_000 + c1.c.energy_nj / NJ_WH);
}

#[test]
fn scenario_unplug() {
    let (mut m, mut c1) = plugged(saved(50_000, 12_400, true));
    c1.reading(Some(false));
    assert!(!c1.observe(&mut m).closed.is_some());
    assert!(m.session_open());
    c1.reading(Some(false));
    assert!(c1.observe(&mut m).closed.is_some());
    assert!(!m.session_open());
    assert_eq!(m.session_wh(), 12_400);
    c1.idle(600_000);
    assert!(!c1.observe(&mut m).closed.is_some(), "the close saves once");
    assert_eq!(m.session_wh(), 12_400);
}

#[test]
fn scenario_one_reading_without_a_vehicle() {
    let (mut m, mut c1) = plugged(saved(50_000, 12_400, true));
    c1.reading(Some(false));
    let _ = c1.observe(&mut m);
    c1.reading(Some(true));
    let _ = c1.observe(&mut m);
    assert!(m.session_open());
    assert_eq!(m.session_wh(), 12_400);
}

#[test]
fn scenario_plug_in_after_a_previous_session() {
    let mut m = Meter::restore(saved(50_000, 12_400, false));
    let mut c1 = Core1::default();
    c1.unplug();
    let _ = c1.observe(&mut m);
    c1.plug_in();
    let out = c1.observe(&mut m);
    assert!(!out.closed.is_some());
    assert!(m.session_open());
    assert_eq!((m.session_wh(), m.session_charge_time_s()), (0, 0));
}

#[test]
fn plug_in_then_unplug_in_one_window() {
    let mut m = Meter::restore(saved(50_000, 12_400, false));
    let mut c1 = Core1::default();
    c1.unplug();
    c1.charge(5000, P16_UW); // counted while closed: total only (not possible on a real one)
    let _ = c1.observe(&mut m);
    c1.plug_in();
    let at = c1.c.energy_nj;
    c1.charge(3_600_000, P16_UW);
    c1.unplug();
    let out = c1.observe(&mut m);
    assert!(out.closed.is_some(), "the close saves");
    assert!(!m.session_open());
    assert_eq!(m.session_wh(), (c1.c.energy_nj - at) / NJ_WH);
    assert_eq!(m.session_charge_time_s(), 3600);
    assert_eq!(m.total_wh(), 50_000 + c1.c.energy_nj / NJ_WH);
}

#[test]
fn unplug_then_plug_in_in_one_window() {
    let (mut m, mut c1) = plugged(saved(50_000, 12_400, true));
    c1.charge(600_000, P16_UW);
    c1.unplug();
    c1.plug_in();
    let at = c1.c.energy_nj;
    c1.charge(60_000, P16_UW);
    let out = c1.observe(&mut m);
    assert!(out.closed.is_some(), "the plug-in closes the open session");
    assert!(m.session_open());
    assert_eq!(m.session_wh(), (c1.c.energy_nj - at) / NJ_WH);
    assert_eq!(m.session_charge_time_s(), 60);
    assert_eq!(m.total_wh(), 50_000 + c1.c.energy_nj / NJ_WH);
}

#[test]
fn a_plug_in_while_a_session_is_open_saves_the_close() {
    // Core 1 saw the unplug and the plug-in; the meter only sees the plug-in advance.
    let (mut m, mut c1) = plugged(saved(50_000, 12_400, true));
    c1.unplug();
    c1.plug_in();
    let out = c1.observe(&mut m);
    assert!(out.closed.is_some());
    assert!(m.session_open());
    assert_eq!(m.session_wh(), 0);
}

#[test]
fn an_older_or_equal_snapshot_is_ignored() {
    let (mut m, mut c1) = plugged(saved(50_000, 0, true));
    c1.charge(60_000, P16_UW);
    let _ = c1.observe(&mut m);
    let before = (rec(&m), m.total_wh());
    let mut older = c1.clone();
    older.now -= 1000;
    older.c.energy_nj += 10 * NJ_WH;
    older.c.presence = Some(false);
    assert!(older.observe(&mut m).stale);
    let mut same = c1.clone();
    same.c.energy_nj += 10 * NJ_WH;
    same.c.plug_ins += 1;
    assert!(same.observe(&mut m).stale);
    assert_eq!((rec(&m), m.total_wh()), before);
    // The next later snapshot takes its delta from the last one taken.
    c1.charge(1000, P16_UW);
    let _ = c1.observe(&mut m);
    assert_eq!(m.total_wh(), 50_000 + c1.c.energy_nj / NJ_WH);
}

#[test]
fn a_rebaselined_snapshot_holding_a_plug_in() {
    let mut m = Meter::restore(saved(50_000, 12_400, false));
    let mut c1 = Core1::default();
    c1.unplug();
    let _ = c1.observe(&mut m);
    // Far more energy than 62.4 kW over the window: discarded from the total.
    c1.c.energy_nj += 1000 * NJ_WH;
    c1.charge(2000, P16_UW);
    c1.plug_in();
    let at = c1.c.energy_nj;
    c1.charge(3000, P16_UW);
    let out = c1.observe(&mut m);
    assert!(out.rebaselined);
    assert_eq!(m.total_wh(), 50_000, "the delta is discarded");
    assert!(m.session_open(), "steps 4 and 5 still run");
    assert_eq!(
        rec(&m).session_mwh,
        u64::try_from(u128::from(c1.c.energy_nj - at) / NJ_PER_MWH).unwrap()
    );
    // Counting resumes from the new baseline.
    let base = c1.c.energy_nj;
    c1.charge(3_600_000, P16_UW);
    let out = c1.observe(&mut m);
    assert!(!out.rebaselined);
    assert_eq!(
        rec(&m).total_mwh,
        50_000_000 + u64::try_from(u128::from(c1.c.energy_nj - base) / NJ_PER_MWH).unwrap()
    );
}

#[test]
fn an_implausible_charge_time_is_discarded_too() {
    let (mut m, mut c1) = plugged(saved(50_000, 0, true));
    c1.c.charge_ms += 10_000;
    c1.now += 1000;
    let out = c1.observe(&mut m);
    assert!(out.rebaselined);
    assert_eq!(
        m.session_charge_time_s(),
        3600,
        "the saved time, nothing added"
    );
}

#[test]
fn a_plug_in_without_its_point_opens_at_zero_and_is_flagged() {
    let (mut m, mut c1) = plugged(saved(50_000, 12_400, true));
    c1.unplug();
    c1.plug_in();
    c1.c.at_plug_in = None;
    c1.charge(60_000, P16_UW);
    let out = c1.observe(&mut m);
    assert!(out.rebaselined && out.closed.is_some());
    assert!(m.session_open());
    assert_eq!((m.session_wh(), m.session_charge_time_s()), (0, 0));
}

#[test]
fn wrapping_counters_give_the_right_delta() {
    let mut m = Meter::default();
    let mut c1 = Core1::default();
    c1.plug_in();
    // 300 h at full power after boot is about 18.7 MWh: the u64 nJ counter has wrapped.
    c1.now = 300 * 3_600_000;
    c1.c.energy_nj = u64::MAX - 5 * NJ_WH + 1;
    let _ = c1.observe(&mut m);
    let total0 = rec(&m).total_mwh;
    c1.now += 3_600_000;
    c1.c.energy_nj = c1.c.energy_nj.wrapping_add(10 * NJ_WH);
    let out = c1.observe(&mut m);
    assert!(!out.rebaselined);
    assert_eq!(rec(&m).total_mwh - total0, 10_000);
}

#[test]
fn scenario_idle_charger_is_never_dirty() {
    let (mut m, mut c1) = plugged(saved(50_000, 12_400, true));
    m.mark_saved(rec(&m));
    for _ in 0..2880 {
        c1.idle(30_000);
        c1.reading(Some(true));
        assert!(!c1.observe(&mut m).closed.is_some());
    }
    assert!(!m.dirty());
    c1.charge(4000, P16_UW);
    let _ = c1.observe(&mut m);
    assert!(m.dirty(), "charge time and energy changed");
    m.mark_saved(rec(&m));
    assert!(!m.dirty());
}

#[test]
fn fresh_meter_is_zero_closed_and_importable() {
    let m = Meter::default();
    assert_eq!(rec(&m), Saved::FRESH);
    assert!(m.importable() && !m.session_open() && !m.dirty());
}

/// A settled meter: imported once to 1235000 Wh, with an open session.
fn imported() -> (Meter, Core1) {
    let mut s = saved(1_235_000, 2_000, true);
    s.importable = false;
    plugged(s)
}

#[test]
fn scenario_reset() {
    let (mut m, mut c1) = imported();
    let staged = m.stage_reset().unwrap();
    assert_eq!(
        staged,
        Saved {
            session_open: true,
            ..Saved::FRESH
        }
    );
    assert_eq!(m.staged(), Some(staged));
    assert_eq!(m.total_wh(), 1_235_000, "nothing applies before the store");
    c1.charge(3_600_000, P16_UW);
    let _ = c1.observe(&mut m);
    assert!(m.apply_staged());
    let counted = c1.c.energy_nj / NJ_WH;
    assert_eq!(m.total_wh(), counted, "zero plus the energy since staging");
    assert_eq!(m.session_wh(), counted);
    assert!(m.session_open() && m.importable());
    assert_eq!(m.staged(), None);
    assert!(m.dirty(), "the energy since staging is not stored yet");
}

#[test]
fn reset_keeps_a_session_started_after_staging() {
    let (mut m, mut c1) = imported();
    let _ = m.stage_reset().unwrap();
    c1.charge(60_000, P16_UW);
    c1.unplug();
    c1.plug_in();
    let at = c1.c.energy_nj;
    c1.charge(60_000, P16_UW);
    let _ = c1.observe(&mut m);
    assert!(m.apply_staged());
    assert_eq!(m.session_wh(), (c1.c.energy_nj - at) / NJ_WH);
    assert_eq!(m.total_wh(), c1.c.energy_nj / NJ_WH);
}

#[test]
fn nothing_can_be_saved_while_a_reset_or_import_is_staged() {
    let (mut m, mut c1) = imported();
    c1.charge(600_000, P16_UW);
    let _ = c1.observe(&mut m);
    let before = rec(&m);
    assert!(m.dirty());
    let _ = m.stage_reset().unwrap();
    assert_eq!(
        m.save_record(),
        None,
        "values read before the reset are never stored"
    );
    assert!(!m.dirty());
    // Still none after a session close while staged; the close save waits for the job.
    c1.unplug();
    assert!(c1.observe(&mut m).closed.is_some());
    assert_eq!(m.save_record(), None);
    assert!(m.apply_staged());
    let after = rec(&m);
    assert_ne!(after, before);
    assert_eq!(after.total_mwh, 0, "built from the applied meter");
    assert!(!after.session_open && after.importable);
    // The same after an abandoned job: saves come back with the unchanged values.
    c1.plug_in();
    c1.charge(600_000, P16_UW);
    let _ = c1.observe(&mut m);
    let before = rec(&m);
    let _ = m.stage_reset().unwrap();
    assert_eq!(m.save_record(), None);
    m.abandon_staged();
    assert_eq!(m.save_record(), Some(before));
}

#[test]
fn scenario_reset_not_saved() {
    let (mut m, mut c1) = imported();
    c1.charge(1000, P16_UW);
    let _ = c1.observe(&mut m);
    let before = rec(&m);
    let _ = m.stage_reset().unwrap();
    m.abandon_staged();
    assert_eq!(rec(&m), before);
    assert!(!m.importable());
    assert!(!m.apply_staged(), "nothing left to apply");
    assert_eq!(rec(&m), before);
}

#[test]
fn scenario_three_phase_import_during_a_session() {
    let mut s = saved(0, 2_000, true);
    s.importable = true;
    let (mut m, mut c1) = plugged(s);
    let staged = m.stage_import(400_000, 3, 0).unwrap();
    assert_eq!(staged.total_mwh, 1_202_000_000);
    assert!(!staged.importable);
    assert_eq!(m.stage_import(400_000, 3, 0), Err(StageError::Busy));
    assert_eq!(m.stage_reset(), Err(StageError::Busy));
    c1.charge(3_600_000, P16_UW);
    let _ = c1.observe(&mut m);
    assert!(m.apply_staged());
    let counted = c1.c.energy_nj / NJ_WH;
    assert_eq!(m.total_wh(), 1_202_000 + counted);
    assert_eq!(m.session_wh(), 2_000 + counted, "the session is untouched");
    assert_eq!(
        m.stage_import(400_000, 3, 0),
        Err(StageError::NotImportable)
    );
    let _ = m.stage_reset().unwrap();
    assert!(m.apply_staged());
    assert!(
        m.stage_import(400_000, 3, 0).is_ok(),
        "allowed again after a reset"
    );
}

#[test]
fn scenario_import_after_weeks_of_use() {
    let mut s = saved(80_000, 12_400, false);
    s.importable = true;
    let mut m = Meter::restore(s);
    let mut c1 = Core1::default();
    c1.unplug();
    let _ = c1.observe(&mut m);
    let staged = m.stage_import(395_000, 1, 0).unwrap();
    assert_eq!(
        staged.total_mwh, 395_000_000,
        "a closed session is in $GU already"
    );
    assert!(m.apply_staged());
    assert_eq!(m.total_wh(), 395_000);
    assert!(!m.importable());
}

#[test]
fn scenario_import_while_the_vehicle_is_being_unplugged() {
    let mut s = saved(0, 2_000, true);
    s.importable = true;
    let (mut m, mut c1) = plugged(s);
    c1.reading(Some(false));
    let _ = c1.observe(&mut m);
    let before = rec(&m);
    assert_eq!(
        m.stage_import(400_000, 1, 0),
        Err(StageError::SessionChanging)
    );
    assert_eq!(m.staged(), None);
    assert_eq!(rec(&m), before);
    // Closed and agreeing again: allowed.
    c1.reading(Some(false));
    let _ = c1.observe(&mut m);
    assert!(m.stage_import(400_000, 1, 0).is_ok());
}

#[test]
fn a_status_reading_before_the_gu_answer_never_passes_the_import_check() {
    let mut s = saved(0, 2_000, true);
    s.importable = true;
    let (mut m, mut c1) = plugged(s);
    // The controller adds its session to $GU at unplug, before Nova has a reading of it.
    c1.idle(1000);
    let gu_at = c1.now;
    assert!(
        m.session_settled(),
        "the reading before $GU still shows the vehicle"
    );
    assert_eq!(
        m.stage_import(400_000, 1, gu_at),
        Err(StageError::SessionChanging)
    );
    let r = m.last_reading_at_ms().unwrap();
    assert_eq!(
        m.stage_import(400_000, 1, r),
        Err(StageError::SessionChanging),
        "a reading at the same time as the answer is not later"
    );
    // The first reading after the answer shows the unplug in progress: still refused.
    c1.reading(Some(false));
    let _ = c1.observe(&mut m);
    assert_eq!(
        m.stage_import(400_000, 1, gu_at),
        Err(StageError::SessionChanging)
    );
    c1.reading(Some(false));
    let _ = c1.observe(&mut m);
    assert!(m.last_reading_at_ms().unwrap() > gu_at);
    let staged = m.stage_import(400_000, 1, gu_at).unwrap();
    assert_eq!(
        staged.total_mwh, 400_000_000,
        "the closed session is in $GU"
    );
}

#[test]
fn import_refused_before_any_reading_and_on_a_boot_reading() {
    let mut m = Meter::default();
    assert_eq!(m.stage_import(1, 1, 0), Err(StageError::SessionChanging));
    let mut c1 = Core1::default();
    c1.plug_in();
    let _ = c1.observe(&mut m);
    assert!(m.session_settled());
    c1.reading(None);
    let _ = c1.observe(&mut m);
    assert_eq!(m.stage_import(1, 1, 0), Err(StageError::SessionChanging));
}

// ---- the session that closes and its date (m4-session-history 1.1) ----

/// 2027-01-01 10:00:00 UTC.
const TEN: u32 = 1_798_797_600;

/// A meter that has just seen a vehicle arrive at `utc_s`.
fn opened(utc_s: Option<u32>) -> (Meter, Core1) {
    let mut m = Meter::default();
    let mut c1 = Core1::default();
    c1.unplug();
    let _ = c1.observe(&mut m);
    c1.plug_in();
    assert_eq!(c1.observe_at(&mut m, utc_s).closed, None);
    (m, c1)
}

/// `wh` counted over `s` seconds.
fn take(c1: &mut Core1, s: u64, wh: u64) {
    c1.charge(s * 1000, wh * NJ_WH / (s * 1000));
}

#[test]
fn scenario_charge_with_a_pause() {
    let (mut m, mut c1) = opened(Some(TEN));
    take(&mut c1, 1800, 4000);
    let _ = c1.observe(&mut m);
    c1.idle(600_000);
    let _ = c1.observe(&mut m);
    take(&mut c1, 1200, 2500);
    c1.unplug();
    assert_eq!(
        c1.observe(&mut m).closed,
        Some(ClosedSession {
            started_at_s: TEN,
            charge_time_s: 3000,
            energy_wh: 6500,
        })
    );
    c1.idle(500);
    assert_eq!(c1.observe(&mut m).closed, None, "returned once");
}

#[test]
fn scenario_next_vehicle_in_the_same_snapshot() {
    let (mut m, mut c1) = opened(Some(TEN));
    take(&mut c1, 3600, 5000);
    let _ = c1.observe(&mut m);
    c1.unplug();
    c1.plug_in();
    let closed = c1.observe_at(&mut m, Some(TEN + 3600)).closed;
    assert_eq!(
        closed.map(|s| (s.started_at_s, s.energy_wh)),
        Some((TEN, 5000))
    );
    assert!(m.session_open());
    assert_eq!(m.session_wh(), 0);
    assert_eq!(rec(&m).session_started_at_s, TEN + 3600);
}

#[test]
fn one_snapshot_that_closes_two_sessions_returns_the_older_one() {
    let (mut m, mut c1) = opened(Some(TEN));
    take(&mut c1, 3600, 5000);
    let _ = c1.observe(&mut m);
    c1.unplug();
    c1.plug_in();
    take(&mut c1, 60, 200);
    c1.unplug();
    let closed = c1.observe_at(&mut m, Some(TEN + 3700)).closed;
    assert_eq!(
        closed.map(|s| (s.started_at_s, s.energy_wh)),
        Some((TEN, 5000))
    );
    assert!(!m.session_open());
    assert_eq!(m.session_wh(), 200);
}

#[test]
fn a_session_opened_and_closed_in_one_snapshot_has_its_date() {
    let mut m = Meter::default();
    let mut c1 = Core1::default();
    c1.unplug();
    let _ = c1.observe(&mut m);
    c1.plug_in();
    take(&mut c1, 60, 200);
    c1.unplug();
    let closed = c1.observe_at(&mut m, Some(TEN)).closed;
    assert_eq!(
        closed.map(|s| (s.started_at_s, s.energy_wh)),
        Some((TEN, 200))
    );
}

#[test]
fn scenario_clock_set_after_the_plug_in() {
    let (mut m, mut c1) = opened(None);
    m.mark_saved(rec(&m));
    c1.idle(300_000);
    let _ = c1.observe_at(&mut m, Some(TEN + 300));
    assert_eq!(rec(&m).session_started_at_s, TEN);
    assert!(!m.dirty(), "a date alone never causes a save");
    // Set once: later clocks change nothing.
    c1.idle(1000);
    let _ = c1.observe_at(&mut m, Some(TEN + 9000));
    assert_eq!(rec(&m).session_started_at_s, TEN);
}

#[test]
fn the_clock_set_in_the_snapshot_of_the_unplug_dates_the_session() {
    let (mut m, mut c1) = opened(None);
    c1.idle(300_000 - 2);
    c1.unplug();
    let closed = c1.observe_at(&mut m, Some(TEN + 300)).closed;
    assert_eq!(closed.map(|s| s.started_at_s), Some(TEN));
}

#[test]
fn scenario_clock_never_set_before_a_restart() {
    let (mut m, mut c1) = opened(None);
    take(&mut c1, 60, 200);
    let _ = c1.observe(&mut m);
    let mut m = Meter::restore(rec(&m));
    let mut c1 = Core1::default();
    c1.plug_in();
    // The clock of the new boot does not say when the session opened.
    let _ = c1.observe_at(&mut m, Some(TEN));
    c1.unplug();
    let closed = c1.observe_at(&mut m, Some(TEN + 1)).closed;
    assert_eq!(
        closed.map(|s| (s.started_at_s, s.energy_wh)),
        Some((0, 200))
    );
}

#[test]
fn scenario_restart_during_a_session() {
    let (mut m, mut c1) = opened(Some(TEN));
    take(&mut c1, 60, 200);
    let _ = c1.observe(&mut m);
    let mut m = Meter::restore(rec(&m));
    let mut c1 = Core1::default();
    c1.plug_in();
    let _ = c1.observe_at(&mut m, Some(TEN + 600));
    take(&mut c1, 60, 300);
    c1.unplug();
    let closed = c1.observe_at(&mut m, Some(TEN + 700)).closed;
    assert_eq!(
        closed,
        Some(ClosedSession {
            started_at_s: TEN,
            charge_time_s: 120,
            energy_wh: 500,
        })
    );
}

#[test]
fn a_vehicle_seen_at_boot_without_an_open_session_gets_that_moment() {
    let mut m = Meter::restore(saved(50_000, 1_000, false));
    let mut c1 = Core1::default();
    c1.plug_in();
    let _ = c1.observe_at(&mut m, Some(TEN));
    assert_eq!(rec(&m).session_started_at_s, TEN);
}

#[test]
fn a_reset_and_an_import_keep_the_date() {
    let (mut m, mut c1) = opened(Some(TEN));
    take(&mut c1, 3600, 7000);
    let _ = c1.observe(&mut m);
    assert_eq!(m.stage_reset().unwrap().session_started_at_s, TEN);
    assert!(m.apply_staged() && !m.dirty());
    let imported = m.stage_import(400_000, 1, 0).unwrap();
    assert_eq!(imported.session_started_at_s, TEN);
    assert!(m.apply_staged() && !m.dirty());
    take(&mut c1, 1200, 2000);
    c1.unplug();
    assert_eq!(
        c1.observe(&mut m).closed,
        Some(ClosedSession {
            started_at_s: TEN,
            charge_time_s: 1200,
            energy_wh: 2000,
        })
    );
}

#[test]
fn a_date_that_comes_while_a_reset_is_staged_is_kept() {
    let (mut m, mut c1) = opened(None);
    take(&mut c1, 60, 200);
    let _ = c1.observe(&mut m);
    assert_eq!(m.stage_reset().unwrap().session_started_at_s, 0);
    c1.idle(240_000);
    let _ = c1.observe_at(&mut m, Some(TEN + 300));
    assert!(m.apply_staged());
    assert!(!m.dirty(), "the date waits for the next save");
    assert_eq!(rec(&m).session_started_at_s, TEN);
}

#[test]
fn a_session_that_ends_while_a_reset_is_staged_has_what_it_held() {
    let (mut m, mut c1) = opened(Some(TEN));
    take(&mut c1, 3600, 7000);
    let _ = c1.observe(&mut m);
    let _ = m.stage_reset().unwrap();
    c1.unplug();
    assert_eq!(c1.observe(&mut m).closed.map(|s| s.energy_wh), Some(7000));
}

// ---- Property tests (task 1.5) ----

/// One core-1 step of the generated run.
#[derive(Clone, Debug)]
enum Step {
    /// Charge for `ms` at `power` (fraction of the maximum, ‰) when a vehicle may be there.
    Charge {
        ms: u64,
        permille: u64,
    },
    Idle(u64),
    /// A status reading; `None` is a boot reading.
    Reading(Option<bool>),
    Publish,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => (1u64..=10_000, 0u64..=1000).prop_map(|(ms, permille)| Step::Charge { ms, permille }),
        1 => (1u64..=400_000).prop_map(Step::Idle),
        3 => proptest::option::weighted(0.9, any::<bool>()).prop_map(Step::Reading),
        4 => Just(Step::Publish),
    ]
}

fn restored() -> impl Strategy<Value = Saved> {
    (
        0u64..=1u64 << 40,
        0u64..=1u64 << 30,
        any::<u32>(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(
            |(total_mwh, session_mwh, session_time_s, session_open, importable)| Saved {
                total_mwh,
                session_mwh,
                session_time_s,
                session_open,
                importable,
                session_started_at_s: 0,
            },
        )
}

/// Run core 1 through `steps`; the snapshots published, in order.
fn run(steps: &[Step]) -> Vec<(u64, EnergyCounters)> {
    let mut c1 = Core1::default();
    let mut out = Vec::new();
    for s in steps {
        match *s {
            // No charge once core 1 knows the vehicle gone.
            Step::Charge { ms, permille } if c1.c.presence != Some(false) => {
                c1.charge(ms, P_MAX_UW / 1000 * permille)
            }
            Step::Charge { ms, .. } | Step::Idle(ms) => c1.idle(ms),
            Step::Reading(raw) => c1.reading(raw),
            Step::Publish => {
                c1.now += 1;
                out.push((c1.now, c1.c));
            }
        }
    }
    out.push((c1.now + 1, c1.c));
    out
}

fn mwh(nj: u64) -> u64 {
    u64::try_from(u128::from(nj) / NJ_PER_MWH).unwrap()
}

/// The visible values, staged or not.
fn values(m: &Meter) -> (u64, u64, u32, bool, bool) {
    (
        m.total_wh(),
        m.session_wh(),
        m.session_charge_time_s(),
        m.session_open(),
        m.importable(),
    )
}

/// The session matches the energy and time since the last plug-in of this boot.
fn session_since_plug_in(m: &Meter, c: &EnergyCounters) -> Result<(), TestCaseError> {
    if c.plug_ins > 0 {
        let (at_nj, at_ms) = c.at_plug_in.unwrap();
        let r = rec(m);
        prop_assert_eq!(r.session_mwh, mwh(c.energy_nj - at_nj));
        prop_assert_eq!(u64::from(r.session_time_s), (c.charge_ms - at_ms) / 1000);
        prop_assert_eq!(r.session_open, c.presence == Some(true));
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// The total never decreases and is exact; the session is the energy since the last
    /// plug-in of this boot; a meter that misses snapshots or gets older ones again ends in
    /// the same state as one that saw them all. These exact claims exclude re-baselined
    /// windows (a discarded delta is lost by design): the model only produces plausible
    /// deltas, and the test asserts that none was re-baselined.
    #[test]
    fn missed_or_repeated_snapshots_change_nothing(
        start in restored(),
        steps in proptest::collection::vec(step(), 1..80),
        delivery in proptest::collection::vec((0u8..4, any::<prop::sample::Index>()), 81),
    ) {
        let snaps = run(&steps);
        let mut all = Meter::restore(start);
        let mut some = Meter::restore(start);
        let mut seen: Vec<usize> = Vec::new();
        let mut last_total = start.total_mwh;
        for (i, (at, c)) in snaps.iter().enumerate() {
            let out = all.observe(*at, c, None);
            prop_assert!(!out.stale && !out.rebaselined);
            let total = rec(&all).total_mwh;
            prop_assert!(total >= last_total);
            last_total = total;
            prop_assert_eq!(total, start.total_mwh + mwh(c.energy_nj));
            session_since_plug_in(&all, c)?;

            let (choice, replay) = delivery[i];
            let is_last = i + 1 == snaps.len();
            if choice == 0 && !is_last {
                continue; // missed
            }
            let before = rec(&some).total_mwh;
            let _ = some.observe(*at, c, None);
            prop_assert!(rec(&some).total_mwh >= before);
            seen.push(i);
            if choice >= 2 {
                // An older or the same snapshot again: ignored.
                let j = seen[replay.index(seen.len())];
                let (old_at, old) = &snaps[j];
                let r = rec(&some);
                prop_assert!(some.observe(*old_at, old, None).stale);
                prop_assert_eq!(rec(&some), r);
            }
        }
        let (_, last) = snaps.last().unwrap();
        prop_assert_eq!(rec(&some).total_mwh, rec(&all).total_mwh);
        if last.plug_ins > 0 {
            prop_assert_eq!(rec(&some), rec(&all));
            session_since_plug_in(&some, last)?;
        }
    }

    /// The clock changes the dates and nothing else: same values, same saves due, same closes. A
    /// session keeps the first date it gets.
    #[test]
    fn the_clock_changes_only_the_dates(
        start in restored(),
        steps in proptest::collection::vec(step(), 1..80),
        clocks in proptest::collection::vec(proptest::option::of(1u32..=u32::MAX), 81),
        saves in proptest::collection::vec(any::<bool>(), 81),
    ) {
        let undated = |r: Saved| Saved { session_started_at_s: 0, ..r };
        let mut dated = Meter::restore(start);
        let mut plain = Meter::restore(start);
        let mut last = (false, 0);
        for (i, (at, c)) in run(&steps).iter().enumerate() {
            let a = dated.observe(*at, c, clocks[i]);
            let b = plain.observe(*at, c, None);
            prop_assert_eq!(b.closed.map(|s| s.started_at_s).unwrap_or(0), 0);
            prop_assert_eq!(a.closed.map(|s| ClosedSession { started_at_s: 0, ..s }), b.closed);
            prop_assert_eq!(undated(rec(&dated)), rec(&plain));
            prop_assert_eq!(dated.dirty(), plain.dirty());
            let now = (dated.session_open(), rec(&dated).session_started_at_s);
            if last.0 && last.1 != 0 {
                prop_assert_eq!(a.closed.map_or(now.1, |s| s.started_at_s), last.1);
            }
            last = now;
            if saves[i] {
                dated.mark_saved(rec(&dated));
                plain.mark_saved(rec(&plain));
            }
        }
    }

    /// The total decreases only when a staged reset or import applies, and then becomes the
    /// staged value plus the energy counted since staging. While one is staged nothing can be
    /// saved, and an import passes its session check only on a status reading later than the
    /// `$GU` answer.
    #[test]
    fn total_decreases_only_by_reset_or_import(
        start in restored(),
        steps in proptest::collection::vec(step(), 1..60),
        ops in proptest::collection::vec((0u8..8, 0u64..=1_000_000, any::<bool>(), -3i64..=3), 60),
    ) {
        let snaps = run(&steps);
        let mut m = Meter::restore(start);
        let mut last_wh = m.total_wh();
        // The staged record and the counters of the snapshot it was staged on.
        let mut staged: Option<(Saved, EnergyCounters)> = None;
        for (i, (at, c)) in snaps.iter().enumerate() {
            let _ = m.observe(*at, c, None);
            prop_assert!(m.total_wh() >= last_wh, "decreased without a reset or import");
            last_wh = m.total_wh();
            prop_assert_eq!(m.save_record().is_none(), staged.is_some());
            prop_assert!(!(staged.is_some() && m.dirty()));
            let (op, wh, three, gu_offset) = ops.get(i).copied().unwrap_or((7, 0, false, 0));
            match op {
                0 => {
                    let r = m.stage_reset();
                    prop_assert_eq!(r.is_ok(), staged.is_none());
                    if let Ok(rec) = r {
                        prop_assert_eq!(rec.total_mwh, 0);
                        staged = Some((rec, *c));
                    }
                }
                1 => {
                    let phases = if three { 3 } else { 1 };
                    let gu_at = c.reading_at_ms.unwrap_or(0).saturating_add_signed(gu_offset);
                    let settled = c.settled
                        && c.presence == Some(m.session_open())
                        && c.reading_at_ms.is_some_and(|r| r > gu_at);
                    let expect = if staged.is_some() {
                        Err(StageError::Busy)
                    } else if !m.importable() {
                        Err(StageError::NotImportable)
                    } else if !settled {
                        Err(StageError::SessionChanging)
                    } else {
                        Ok(())
                    };
                    let session = if expect.is_ok() && m.session_open() {
                        rec(&m).session_mwh
                    } else {
                        0
                    };
                    let r = m.stage_import(wh, phases, gu_at);
                    prop_assert_eq!(r.map(|_| ()), expect);
                    if let Ok(rec) = r {
                        prop_assert_eq!(rec.total_mwh, wh * u64::from(phases) * 1000 + session);
                        staged = Some((rec, *c));
                    }
                }
                2 | 3 => {
                    let applied = m.apply_staged();
                    prop_assert_eq!(applied, staged.is_some());
                    if let Some((staged_rec, s)) = staged.take() {
                        let r = rec(&m);
                        prop_assert_eq!(
                            r.total_mwh,
                            staged_rec.total_mwh + mwh(c.energy_nj - s.energy_nj)
                        );
                        prop_assert_eq!(r.importable, staged_rec.importable);
                        prop_assert_eq!(m.dirty(), r != staged_rec);
                        // A reset zeroes the session it was staged on (exact once a plug-in of
                        // this boot started it); a session started since is kept whole.
                        let reset = staged_rec.importable;
                        if reset && s.plug_ins > 0 {
                            let (from_nj, from_ms) = if c.plug_ins == s.plug_ins {
                                (s.energy_nj, s.charge_ms)
                            } else {
                                c.at_plug_in.unwrap()
                            };
                            prop_assert_eq!(r.session_mwh, mwh(c.energy_nj - from_nj));
                            prop_assert_eq!(
                                u64::from(r.session_time_s),
                                (c.charge_ms - from_ms) / 1000
                            );
                        }
                        last_wh = m.total_wh();
                    }
                }
                4 => {
                    let before = values(&m);
                    m.abandon_staged();
                    staged = None;
                    prop_assert_eq!(values(&m), before);
                }
                _ => {}
            }
        }
    }
}
