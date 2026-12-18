//! Spec `energy-meter` scenarios of core 0's meter (change `m2-phases-energy-meter`, tasks 1.4
//! and 1.5): restore, deltas from core 1's counters, sessions from plug-ins and the debounced
//! presence, reset and import. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::ChargerHarness;
use evse_core::charger::EnergyCounters;
use evse_core::energy::{Meter, Observation, Saved, StageError, NJ_PER_MWH};
use link_support::FakeController;
use proptest::prelude::*;

const NJ_WH: u64 = 3_600_000_000_000;
/// 230 V × 16 A single-phase, µW.
const P16_UW: u64 = 230_000 * 16_000;
/// Highest power core 1 can count, µW.
const P_MAX_UW: u64 = 260_000 * 80_000 * 3;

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
        m.observe(self.now, &self.c)
    }
}

fn saved(total_wh: u64, session_wh: u64, session_open: bool) -> Saved {
    Saved {
        total_mwh: total_wh * 1000,
        session_mwh: session_wh * 1000,
        session_time_s: 3600,
        session_open,
        importable: false,
    }
}

/// A meter restored from `s` with a vehicle seen plugged by core 1 since boot.
fn plugged(s: Saved) -> (Meter, Core1) {
    let mut m = Meter::restore(s);
    let mut c1 = Core1::default();
    c1.plug_in();
    assert!(!c1.observe(&mut m).save_now);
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
            let _ = m.observe(h.now, &h.ch.state(h.now).energy);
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
    assert_eq!(m.record().total_mwh, 1000);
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
    assert!(!out.save_now);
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
        m.session_open() && !out.save_now,
        "one reading never closes"
    );
    c1.reading(Some(false));
    let out = c1.observe(&mut m);
    assert!(!m.session_open());
    assert!(out.save_now && m.dirty());
    assert_eq!(m.session_wh(), 12_400);
    assert_eq!(m.record().session_mwh, 12_400_000);
    assert_eq!(m.record().session_time_s, 3600);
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
    assert!(!out.save_now);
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
    assert!(!c1.observe(&mut m).save_now);
    assert!(m.session_open());
    c1.reading(Some(false));
    assert!(c1.observe(&mut m).save_now);
    assert!(!m.session_open());
    assert_eq!(m.session_wh(), 12_400);
    c1.idle(600_000);
    assert!(!c1.observe(&mut m).save_now, "the close saves once");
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
    assert!(!out.save_now);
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
    assert!(out.save_now, "the close saves");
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
    assert!(out.save_now, "the plug-in closes the open session");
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
    assert!(out.save_now);
    assert!(m.session_open());
    assert_eq!(m.session_wh(), 0);
}

#[test]
fn an_older_or_equal_snapshot_is_ignored() {
    let (mut m, mut c1) = plugged(saved(50_000, 0, true));
    c1.charge(60_000, P16_UW);
    let _ = c1.observe(&mut m);
    let before = (m.record(), m.total_wh());
    let mut older = c1.clone();
    older.now -= 1000;
    older.c.energy_nj += 10 * NJ_WH;
    older.c.presence = Some(false);
    assert!(older.observe(&mut m).stale);
    let mut same = c1.clone();
    same.c.energy_nj += 10 * NJ_WH;
    same.c.plug_ins += 1;
    assert!(same.observe(&mut m).stale);
    assert_eq!((m.record(), m.total_wh()), before);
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
        m.record().session_mwh,
        u64::try_from(u128::from(c1.c.energy_nj - at) / NJ_PER_MWH).unwrap()
    );
    // Counting resumes from the new baseline.
    let base = c1.c.energy_nj;
    c1.charge(3_600_000, P16_UW);
    let out = c1.observe(&mut m);
    assert!(!out.rebaselined);
    assert_eq!(
        m.record().total_mwh,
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
fn wrapping_counters_give_the_right_delta() {
    let mut m = Meter::default();
    let mut c1 = Core1::default();
    c1.plug_in();
    // 300 h at full power after boot is about 18.7 MWh: the u64 nJ counter has wrapped.
    c1.now = 300 * 3_600_000;
    c1.c.energy_nj = u64::MAX - 5 * NJ_WH + 1;
    let _ = c1.observe(&mut m);
    let total0 = m.record().total_mwh;
    c1.now += 3_600_000;
    c1.c.energy_nj = c1.c.energy_nj.wrapping_add(10 * NJ_WH);
    let out = c1.observe(&mut m);
    assert!(!out.rebaselined);
    assert_eq!(m.record().total_mwh - total0, 10_000);
}

#[test]
fn scenario_idle_charger_is_never_dirty() {
    let (mut m, mut c1) = plugged(saved(50_000, 12_400, true));
    m.mark_saved(m.record());
    for _ in 0..2880 {
        c1.idle(30_000);
        c1.reading(Some(true));
        assert!(!c1.observe(&mut m).save_now);
    }
    assert!(!m.dirty());
    c1.charge(4000, P16_UW);
    let _ = c1.observe(&mut m);
    assert!(m.dirty(), "charge time and energy changed");
    m.mark_saved(m.record());
    assert!(!m.dirty());
}

#[test]
fn fresh_meter_is_zero_closed_and_importable() {
    let m = Meter::default();
    assert_eq!(m.record(), Saved::FRESH);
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
fn scenario_reset_not_saved() {
    let (mut m, mut c1) = imported();
    c1.charge(1000, P16_UW);
    let _ = c1.observe(&mut m);
    let before = m.record();
    let _ = m.stage_reset().unwrap();
    m.abandon_staged();
    assert_eq!(m.record(), before);
    assert!(!m.importable());
    assert!(!m.apply_staged(), "nothing left to apply");
    assert_eq!(m.record(), before);
}

#[test]
fn scenario_three_phase_import_during_a_session() {
    let mut s = saved(0, 2_000, true);
    s.importable = true;
    let (mut m, mut c1) = plugged(s);
    let staged = m.stage_import(400_000, 3).unwrap();
    assert_eq!(staged.total_mwh, 1_202_000_000);
    assert!(!staged.importable);
    assert_eq!(m.stage_import(400_000, 3), Err(StageError::Busy));
    assert_eq!(m.stage_reset(), Err(StageError::Busy));
    c1.charge(3_600_000, P16_UW);
    let _ = c1.observe(&mut m);
    assert!(m.apply_staged());
    let counted = c1.c.energy_nj / NJ_WH;
    assert_eq!(m.total_wh(), 1_202_000 + counted);
    assert_eq!(m.session_wh(), 2_000 + counted, "the session is untouched");
    assert_eq!(m.stage_import(400_000, 3), Err(StageError::NotImportable));
    let _ = m.stage_reset().unwrap();
    assert!(m.apply_staged());
    assert!(
        m.stage_import(400_000, 3).is_ok(),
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
    let staged = m.stage_import(395_000, 1).unwrap();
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
    let before = m.record();
    assert_eq!(m.stage_import(400_000, 1), Err(StageError::SessionChanging));
    assert_eq!(m.staged(), None);
    assert_eq!(m.record(), before);
    // Closed and agreeing again: allowed.
    c1.reading(Some(false));
    let _ = c1.observe(&mut m);
    assert!(m.stage_import(400_000, 1).is_ok());
}

#[test]
fn import_refused_before_any_reading_and_on_a_boot_reading() {
    let mut m = Meter::default();
    assert_eq!(m.stage_import(1, 1), Err(StageError::SessionChanging));
    let mut c1 = Core1::default();
    c1.plug_in();
    let _ = c1.observe(&mut m);
    assert!(m.session_settled());
    c1.reading(None);
    let _ = c1.observe(&mut m);
    assert_eq!(m.stage_import(1, 1), Err(StageError::SessionChanging));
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

/// The session matches the energy and time since the last plug-in of this boot.
fn session_since_plug_in(m: &Meter, c: &EnergyCounters) -> Result<(), TestCaseError> {
    if c.plug_ins > 0 {
        let (at_nj, at_ms) = c.at_plug_in.unwrap();
        let r = m.record();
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
    /// the same state as one that saw them all.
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
            let out = all.observe(*at, c);
            prop_assert!(!out.stale && !out.rebaselined);
            let total = all.record().total_mwh;
            prop_assert!(total >= last_total);
            last_total = total;
            prop_assert_eq!(total, start.total_mwh + mwh(c.energy_nj));
            session_since_plug_in(&all, c)?;

            let (choice, replay) = delivery[i];
            let is_last = i + 1 == snaps.len();
            if choice == 0 && !is_last {
                continue; // missed
            }
            let before = some.record().total_mwh;
            let _ = some.observe(*at, c);
            prop_assert!(some.record().total_mwh >= before);
            seen.push(i);
            if choice >= 2 {
                // An older or the same snapshot again: ignored.
                let j = seen[replay.index(seen.len())];
                let (old_at, old) = &snaps[j];
                let r = some.record();
                prop_assert!(some.observe(*old_at, old).stale);
                prop_assert_eq!(some.record(), r);
            }
        }
        let (_, last) = snaps.last().unwrap();
        prop_assert_eq!(some.record().total_mwh, all.record().total_mwh);
        if last.plug_ins > 0 {
            prop_assert_eq!(some.record(), all.record());
            session_since_plug_in(&some, last)?;
        }
    }

    /// The total decreases only when a staged reset or import applies, and then becomes the
    /// staged value plus the energy counted since staging.
    #[test]
    fn total_decreases_only_by_reset_or_import(
        start in restored(),
        steps in proptest::collection::vec(step(), 1..60),
        ops in proptest::collection::vec((0u8..8, 0u64..=1_000_000, any::<bool>()), 60),
    ) {
        let snaps = run(&steps);
        let mut m = Meter::restore(start);
        let mut last_total = start.total_mwh;
        // (staged record, energy counted at staging)
        let mut staged: Option<(Saved, u64)> = None;
        for (i, (at, c)) in snaps.iter().enumerate() {
            let _ = m.observe(*at, c);
            let (counted, last) = (c.energy_nj, *c);
            let total = m.record().total_mwh;
            prop_assert!(total >= last_total, "decreased without a reset or import");
            last_total = total;
            let (op, wh, three) = ops.get(i).copied().unwrap_or((7, 0, false));
            match op {
                0 => {
                    let r = m.stage_reset();
                    prop_assert_eq!(r.is_ok(), staged.is_none());
                    if let Ok(rec) = r {
                        prop_assert_eq!(rec.total_mwh, 0);
                        staged = Some((rec, counted));
                    }
                }
                1 => {
                    let phases = if three { 3 } else { 1 };
                    let settled = last.settled && last.presence == Some(m.session_open());
                    let expect = if staged.is_some() {
                        Err(StageError::Busy)
                    } else if !m.importable() {
                        Err(StageError::NotImportable)
                    } else if !settled {
                        Err(StageError::SessionChanging)
                    } else {
                        Ok(())
                    };
                    let session = if m.session_open() { m.record().session_mwh } else { 0 };
                    let r = m.stage_import(wh, phases);
                    prop_assert_eq!(r.map(|_| ()), expect);
                    if let Ok(rec) = r {
                        prop_assert_eq!(rec.total_mwh, wh * u64::from(phases) * 1000 + session);
                        staged = Some((rec, counted));
                    }
                }
                2 | 3 => {
                    let applied = m.apply_staged();
                    prop_assert_eq!(applied, staged.is_some());
                    if let Some((rec, at_stage)) = staged.take() {
                        let r = m.record();
                        prop_assert_eq!(r.total_mwh, rec.total_mwh + mwh(counted - at_stage));
                        prop_assert_eq!(r.importable, rec.importable);
                        prop_assert_eq!(m.dirty(), r != rec);
                        last_total = r.total_mwh;
                    }
                }
                4 => {
                    let r = m.record();
                    m.abandon_staged();
                    staged = None;
                    prop_assert_eq!(m.record(), r);
                }
                _ => {}
            }
        }
    }
}
