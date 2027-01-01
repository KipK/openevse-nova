//! Spec `energy-meter` and `config` scenarios of the meter jobs in the `ConfigManager` (change
//! `m2-phases-energy-meter`, tasks 2.5a, 2.5b, 2.6 and 2.7): saving, the writer order, reset and
//! import, and the factory reset. L1.
//!
//! Core 1 is simulated by its counters only (the `Charger`'s integration is covered in
//! `evse-core`). Oracles read the stored bytes with `common::energy_value`, never with the
//! crate's decoder, and the meter through its getters.
mod common;

use std::collections::BTreeMap;

use common::*;
use config::{
    Completion, ConfigManager, EnergyStageError, EnergyTicket, Op, OpResult, RecordKey, Step,
    ENERGY_CLOSE_SAVE_MIN_SPACING_MS, ENERGY_SAVE_PERIOD_MS, RESET_ORDER,
};
use evse_core::charger::{Mode, UserSettings};
use proptest::prelude::*;

type Flash = BTreeMap<u8, Vec<u8>>;

/// 230 V × 16 A single-phase, µW.
const P16_UW: u64 = 230_000 * 16_000;
const NJ_PER_MWH: u64 = 3_600_000_000;
/// Core 1 publishes a snapshot every 500 ms (A2).
const SNAPSHOT_MS: u64 = 500;

#[derive(Clone, Debug)]
struct Attempt {
    at_ms: u64,
    key: RecordKey,
    /// `None` for an erase.
    bytes: Option<Vec<u8>>,
    ok: bool,
}

/// Nova's `config` task: the manager, a `BTreeMap` flash and a writer that completes every
/// operation at once (unless a test drives it by hand).
struct Unit {
    flash: Flash,
    m: ConfigManager,
    core1: Core1,
    now: u64,
    /// Core 1 counts this power while > 0.
    power_uw: u64,
    /// Stores of these keys fail.
    failing: Vec<RecordKey>,
    attempts: Vec<Attempt>,
    completions: Vec<Completion>,
}

fn load(flash: &Flash) -> ConfigManager {
    let keys: Vec<(RecordKey, &[u8])> = flash
        .iter()
        .map(|(k, b)| (RecordKey::from_u8(*k).expect("known key"), b.as_slice()))
        .collect();
    ConfigManager::load(&keys, [1, 2, 3])
}

/// Commissioned (installer `max_ma`, `phases`), claimed, user Normal at 16000 mA, and the meter
/// `energy` when given.
fn unit_flash(phases: u8, energy: Option<Vec<u8>>) -> Flash {
    let mut f = Flash::new();
    f.insert(1, user_bytes(false, 16_000, None));
    f.insert(2, installer_phases_bytes(32_000, phases));
    f.insert(4, credentials_bytes(0xA5, 0x5A));
    if let Some(e) = energy {
        f.insert(6, e);
    }
    f
}

fn wh(mwh: u64) -> u64 {
    mwh / 1000
}

impl Unit {
    fn boot(flash: Flash) -> Unit {
        let m = load(&flash);
        Unit {
            flash,
            m,
            core1: Core1::default(),
            now: 0,
            power_uw: 0,
            failing: Vec::new(),
            attempts: Vec::new(),
            completions: Vec::new(),
        }
    }

    /// Booted and past the image mark.
    fn marked(flash: Flash) -> Unit {
        let mut u = Unit::boot(flash);
        u.m.image_confirmed();
        u
    }

    /// The `config` task's turn: the latest snapshot, then every step due.
    fn turn(&mut self) {
        let obs = self
            .m
            .observe_energy(self.now, self.now, &self.core1.c.clone(), None);
        assert!(!obs.rebaselined, "the simulated counters are plausible");
        self.flush();
    }

    fn flush(&mut self) {
        for _ in 0..100 {
            match self.m.poll_write(self.now) {
                Some(Step::History(op)) => panic!("no history here: {op:?}"),
                Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
                None => return,
                Some(Step::Report(c)) => self.completions.push(c),
                Some(Step::Run(op)) => self.complete(op),
            }
        }
        panic!("writer loop did not settle");
    }

    /// Perform `op` on flash and report it.
    fn complete(&mut self, op: Op) {
        let key = op.key();
        let ok = !self.failing.contains(&key);
        let bytes = match &op {
            Op::Write { bytes, .. } => Some(bytes.to_vec()),
            Op::Erase { .. } => None,
        };
        if ok {
            match &bytes {
                Some(b) => self.flash.insert(key as u8, b.clone()),
                None => self.flash.remove(&(key as u8)),
            };
        }
        self.attempts.push(Attempt {
            at_ms: self.now,
            key,
            bytes,
            ok,
        });
        if let Some(c) = self.m.done(self.now, key, OpResult::unlatched(ok)) {
            self.completions.push(c);
        }
    }

    /// `ms` of time in snapshot steps, core 1 counting `power_uw` meanwhile.
    fn run_for(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            let dt = SNAPSHOT_MS.min(end - self.now);
            self.now += dt;
            if self.power_uw > 0 {
                self.core1.count(dt, self.power_uw);
            }
            self.turn();
        }
    }

    /// One status reading now, then a turn.
    fn reading(&mut self, raw: bool) {
        self.now += 1;
        self.core1.reading(self.now, raw);
        self.turn();
    }

    fn unplug(&mut self) {
        self.reading(false);
        self.reading(false);
    }

    fn energy_attempts(&self) -> Vec<&Attempt> {
        self.attempts
            .iter()
            .filter(|a| a.key == RecordKey::Energy && a.bytes.is_some())
            .collect()
    }

    fn stored_energy(&self) -> Option<(u64, u64, u32, bool, bool)> {
        self.flash.get(&6).and_then(|b| energy_value(b))
    }

    fn settings(&self, mode: Mode) -> UserSettings {
        UserSettings {
            mode,
            ..self.m.boot_settings()
        }
    }
}

fn value_of(a: &Attempt) -> (u64, u64, u32, bool, bool) {
    energy_value(a.bytes.as_deref().expect("a write")).expect("a valid energy record")
}

/// A unit past the mark with a vehicle plugged since boot (saved session open), not charging.
fn plugged_unit(energy: Vec<u8>) -> Unit {
    let mut u = Unit::marked(unit_flash(1, Some(energy)));
    u.reading(true);
    u
}

// ---- 2.5a: triggers ----

#[test]
fn scenario_long_charge() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    u.power_uw = P16_UW;
    u.run_for(3_600_000);
    u.power_uw = 0;
    u.reading(true);
    let saves = u.energy_attempts();
    assert!(
        (11..=13).contains(&saves.len()),
        "{} periodic saves in an hour",
        saves.len()
    );
    // Every one ≥ 300 s after the previous attempt, with the vehicle plugged throughout.
    for w in saves.windows(2) {
        assert!(w[1].at_ms - w[0].at_ms >= ENERGY_SAVE_PERIOD_MS);
    }
    assert!(saves.iter().all(|a| value_of(a).3), "session stays open");
    let last = value_of(saves.last().expect("saves"));
    assert!(
        wh(last.0) >= 3_680 - 3_680 / 12 - 1,
        "latest values: {last:?}"
    );
}

#[test]
fn scenario_idle_charger() {
    // Plugged in (saved session open) and unplugged (saved session closed).
    for plugged in [true, false] {
        let mut u = Unit::marked(unit_flash(
            1,
            Some(energy_bytes(5_000_000, 1_000_000, 600, plugged, false)),
        ));
        u.reading(plugged);
        u.reading(plugged);
        for _ in 0..24 * 60 {
            u.run_for(60_000);
            u.reading(plugged);
        }
        assert!(u.energy_attempts().is_empty(), "plugged {plugged}");
    }
}

/// m4-session-history D2: the date goes with the next save and never causes one.
#[test]
fn a_date_alone_never_makes_a_save_due() {
    const TEN: u32 = 1_798_797_600;
    let date = |u: &Unit| config::decode_energy(&u.flash[&6]).map(|e| e.session_started_at_s);
    let mut u = Unit::marked(unit_flash(1, None));
    u.reading(true);
    u.power_uw = P16_UW;
    u.run_for(ENERGY_SAVE_PERIOD_MS);
    u.power_uw = 0;
    u.run_for(ENERGY_SAVE_PERIOD_MS);
    assert_eq!(date(&u), Ok(0), "saved before the clock is set");
    let saves = u.energy_attempts().len();
    u.now += 1;
    let age_s = u32::try_from(u.now / 1000).unwrap();
    let counters = u.core1.c;
    let _ =
        u.m.observe_energy(u.now, u.now, &counters, Some(TEN + age_s));
    u.run_for(4 * ENERGY_SAVE_PERIOD_MS);
    assert_eq!(u.energy_attempts().len(), saves);
    assert!(!u.m.energy_save_pending());
    u.power_uw = P16_UW;
    u.run_for(1_000);
    assert_eq!(u.energy_attempts().len(), saves + 1);
    assert_eq!(date(&u), Ok(TEN));
}

#[test]
fn scenario_failed_save() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    u.failing.push(RecordKey::Energy);
    u.power_uw = P16_UW;
    u.run_for(300_000);
    let first = u.energy_attempts();
    assert_eq!(first.len(), 1);
    assert!(!first[0].ok);
    let (failed_at, failed_value) = (first[0].at_ms, value_of(first[0]));
    u.failing.clear();
    u.run_for(299_000);
    assert_eq!(u.energy_attempts().len(), 1, "nothing before 300 s");
    u.run_for(1_000);
    let saves = u.energy_attempts();
    assert_eq!(saves.len(), 2);
    assert!(saves[1].ok);
    assert!(saves[1].at_ms - failed_at >= ENERGY_SAVE_PERIOD_MS);
    // Counting continued: the retry carries the latest values.
    assert!(value_of(saves[1]).0 > failed_value.0);
    assert_eq!(u.stored_energy(), Some(value_of(saves[1])));
}

#[test]
fn a_failed_save_is_retried_earlier_at_a_session_close() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    u.failing.push(RecordKey::Energy);
    u.power_uw = P16_UW;
    u.run_for(300_000);
    u.failing.clear();
    u.power_uw = 0;
    u.run_for(10_000);
    u.unplug();
    // The close save keeps its spacing from the failed attempt, then goes well before 300 s.
    let failed_at = u.energy_attempts()[0].at_ms;
    u.run_for(failed_at + ENERGY_CLOSE_SAVE_MIN_SPACING_MS - u.now);
    let saves = u.energy_attempts();
    assert_eq!(saves.len(), 2);
    assert!(saves[1].ok && !value_of(saves[1]).3);
    assert_eq!(saves[1].at_ms - failed_at, ENERGY_CLOSE_SAVE_MIN_SPACING_MS);
}

#[test]
fn scenario_unplug_saves_at_once() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    u.power_uw = P16_UW;
    u.run_for(60_000);
    u.power_uw = 0;
    u.unplug();
    let saves = u.energy_attempts();
    assert_eq!(saves.len(), 1);
    let (total, session, _, open, _) = value_of(saves[0]);
    assert!(!open);
    assert_eq!(session, total);
    assert_eq!(saves[0].at_ms, u.now);
}

/// The stored meter values, as the oracle reads them.
fn stored_is_meter(u: &Unit) -> bool {
    let m = u.m.energy_meter().save_record().expect("a meter record");
    u.stored_energy()
        == Some((
            m.total_mwh,
            m.session_mwh,
            m.session_time_s,
            m.session_open,
            m.importable,
        ))
}

/// Spec `energy-meter` "Session-close saves are spaced": a faulty pilot opens and closes a
/// session every 3 s for 1 h while core 1 counts.
#[test]
fn scenario_flapping_vehicle() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    let start = u.now;
    u.power_uw = P16_UW;
    let mut closes = 0;
    while u.now - start < 3_600_000 {
        let cycle = u.now;
        u.reading(true);
        u.unplug();
        closes += 1;
        u.run_for(cycle + 3_000 - u.now);
    }
    assert_eq!(closes, 1_200);
    let saves = u.energy_attempts();
    assert!(saves.len() <= 72, "{} saves in an hour", saves.len());
    // Spaced, and never more than one period of counting behind the meter.
    assert!(saves[0].at_ms - start <= ENERGY_SAVE_PERIOD_MS);
    for w in saves.windows(2) {
        let gap = w[1].at_ms - w[0].at_ms;
        assert!(gap >= ENERGY_CLOSE_SAVE_MIN_SPACING_MS, "gap {gap} ms");
        assert!(gap <= ENERGY_SAVE_PERIOD_MS, "gap {gap} ms");
    }
    let last = saves.last().expect("saves").at_ms;
    assert!(u.now - last <= ENERGY_SAVE_PERIOD_MS);
    // The pilot settles unplugged: the last close is stored within one period.
    u.power_uw = 0;
    u.reading(false);
    u.run_for(ENERGY_SAVE_PERIOD_MS);
    assert!(!u.m.energy_meter().session_open());
    assert!(stored_is_meter(&u), "stored {:?}", u.stored_energy());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    /// "A save triggered by a session close SHALL start at least 60 s after the last meter save
    /// attempt": with no restart flush, two saves of the values are never closer, whatever the
    /// readings and a failed save, and the meter is stored within one period once it settles.
    #[test]
    fn saves_of_the_values_are_never_closer_than_the_close_spacing(
        steps in prop::collection::vec((any::<bool>(), 1u64..20_000), 1..200),
        fail_first in any::<bool>(),
    ) {
        let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
        u.power_uw = P16_UW;
        if fail_first {
            u.failing.push(RecordKey::Energy);
        }
        for (plugged, ms) in steps {
            u.reading(plugged);
            u.run_for(ms);
            if u.energy_attempts().len() == 1 {
                u.failing.clear();
            }
        }
        for w in u.energy_attempts().windows(2) {
            let gap = w[1].at_ms - w[0].at_ms;
            prop_assert!(gap >= ENERGY_CLOSE_SAVE_MIN_SPACING_MS, "gap {} ms", gap);
        }
        // Unplugged for good: stored within one period.
        u.power_uw = 0;
        u.unplug();
        u.failing.clear();
        u.run_for(ENERGY_SAVE_PERIOD_MS);
        prop_assert!(stored_is_meter(&u), "stored {:?}", u.stored_energy());
    }
}

#[test]
fn a_close_30_s_after_a_periodic_save_waits_until_60_s_after_it() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    u.power_uw = P16_UW;
    u.run_for(ENERGY_SAVE_PERIOD_MS);
    let periodic = u.energy_attempts()[0].at_ms;
    u.run_for(periodic + 30_000 - u.now);
    u.power_uw = 0;
    u.unplug();
    let due = periodic + ENERGY_CLOSE_SAVE_MIN_SPACING_MS;
    u.run_for(due - 1 - u.now);
    assert_eq!(u.energy_attempts().len(), 1, "not before 60 s");
    assert_eq!(u.m.next_deadline_ms(), Some(due));
    u.run_for(1);
    let saves = u.energy_attempts();
    assert_eq!(saves.len(), 2);
    assert_eq!(saves[1].at_ms, due);
    assert!(!value_of(saves[1]).3, "the close is stored");
    assert!(stored_is_meter(&u));
}

#[test]
fn scenario_installer_restart_during_a_charge() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    u.power_uw = P16_UW;
    u.run_for(300_000);
    assert_eq!(u.energy_attempts().len(), 1);
    u.run_for(200_000);
    // The restart service, with no user write pending and a fast last store (its checks).
    let t_req = u.now;
    assert!(!u.m.user_write_pending());
    assert!(!u.m.energy_attempt_ended_since(t_req));
    assert!(u.m.flush_energy(u.now));
    let op = match u.m.poll_write(u.now) {
        Some(Step::Run(op)) => op,
        other => panic!("expected the flush store, got {other:?}"),
    };
    assert_eq!(op.key(), RecordKey::Energy);
    assert!(!u.m.energy_attempt_ended_since(t_req), "still in flight");
    u.now += 600;
    u.complete(op);
    assert!(u.m.energy_attempt_ended_since(t_req));
    // A later attempt in flight does not hide the one that ended.
    let ticket = u.m.stage_energy_reset().expect("reset staged");
    let reset = match u.m.poll_write(u.now) {
        Some(Step::Run(op)) => op,
        other => panic!("expected the reset store, got {other:?}"),
    };
    assert!(u.m.energy_attempt_ended_since(t_req));
    u.complete(reset);
    assert_eq!(u.completions, [Completion::EnergyStored { ticket }]);
    // The store holds the energy of the 200 s since the last save.
    let saves = u.energy_attempts();
    assert_eq!(saves.len(), 3, "periodic, flush, reset");
    assert!(wh(value_of(saves[1]).0) >= 3_680 * 500 / 3_600 - 1);
}

#[test]
fn an_attempt_started_before_the_request_does_not_count_for_the_restart() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    u.power_uw = P16_UW;
    u.run_for(299_500);
    u.now += 500;
    u.core1.count(500, P16_UW);
    let _ = u.m.observe_energy(u.now, u.now, &u.core1.c.clone(), None);
    let op = match u.m.poll_write(u.now) {
        Some(Step::Run(op)) => op,
        other => panic!("expected the periodic store, got {other:?}"),
    };
    let t_req = u.now + 100;
    u.now = t_req;
    u.core1.count(100, P16_UW);
    let _ = u.m.observe_energy(u.now, u.now, &u.core1.c.clone(), None);
    assert!(u.m.flush_energy(u.now));
    u.now += 300;
    u.complete(op);
    assert!(!u.m.energy_attempt_ended_since(t_req));
    assert!(u.m.energy_save_pending(), "the values changed since");
    u.flush();
    assert!(u.m.energy_attempt_ended_since(t_req));
}

/// Review S1 of 2.5: the restart flushes while a periodic store is in flight, and that store
/// ends with no observation in between, so the meter is clean at `done`. The flush stays due:
/// the next snapshots make the meter dirty and an attempt started after the request follows at
/// once, not 300 s after the store in flight started.
#[test]
fn a_flush_during_a_store_in_flight_is_served_after_it() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    u.power_uw = P16_UW;
    u.run_for(299_500);
    u.now += 500;
    u.core1.count(500, P16_UW);
    let _ = u.m.observe_energy(u.now, u.now, &u.core1.c.clone(), None);
    let op = match u.m.poll_write(u.now) {
        Some(Step::Run(op)) => op,
        other => panic!("expected the periodic store, got {other:?}"),
    };
    u.now += 100;
    let t_req = u.now;
    assert!(u.m.flush_energy(t_req));
    u.now += 300;
    u.complete(op);
    assert!(!u.m.energy_save_pending(), "clean right after the store");
    assert!(!u.m.energy_attempt_ended_since(t_req));
    for _ in 0..4 {
        u.run_for(SNAPSHOT_MS);
    }
    assert!(
        u.m.energy_attempt_ended_since(t_req),
        "the flush store ran within 4 snapshots"
    );
    let saves = u.energy_attempts();
    assert_eq!(saves.len(), 2);
    assert!(saves[1].at_ms - saves[0].at_ms < 3_000);
    // Served: the next save is periodic again.
    u.run_for(60_000);
    assert_eq!(u.energy_attempts().len(), 2);
}

#[test]
fn flush_is_refused_before_the_mark_when_clean_and_during_a_factory_reset() {
    let mut u = Unit::boot(unit_flash(1, Some(energy_bytes(0, 0, 0, true, true))));
    u.reading(true);
    u.power_uw = P16_UW;
    u.run_for(10_000);
    assert!(!u.m.flush_energy(u.now), "before the mark");
    u.m.image_confirmed();
    u.flush();
    // The first save is periodic (spacing from the first observation), so still dirty here.
    assert!(u.m.flush_energy(u.now));
    u.flush();
    u.power_uw = 0;
    assert!(!u.m.flush_energy(u.now), "nothing to save");
    u.power_uw = P16_UW;
    u.run_for(1_000);
    u.m.factory_reset(u.now);
    assert!(!u.m.flush_energy(u.now), "during a factory reset");
}

#[test]
fn user_write_pending_counts_a_limits_change_inside_its_window() {
    let mut u = Unit::marked(unit_flash(1, None));
    u.flush();
    assert!(!u.m.user_write_pending());
    let mut s = u.m.boot_settings();
    s.permanent_ma = 10_000;
    u.m.observe_user(u.now, &s, None, false);
    assert!(!u.m.user_write_due(u.now), "a limits change is not due yet");
    assert!(u.m.user_write_pending());
}

#[test]
fn energy_writes_wait_for_the_mark_with_an_absent_record() {
    let mut u = Unit::boot(unit_flash(1, None));
    u.reading(true);
    u.power_uw = P16_UW;
    u.run_for(600_000);
    u.power_uw = 0;
    u.unplug();
    assert!(
        u.energy_attempts().is_empty(),
        "no energy write before the mark"
    );
    assert_eq!(u.m.next_deadline_ms(), None);
    u.m.image_confirmed();
    u.flush();
    let saves = u.energy_attempts();
    assert_eq!(saves.len(), 1, "the close save, once marked");
    assert!(!value_of(saves[0]).3);
}

#[test]
fn energy_writes_wait_for_the_mark_with_a_present_record() {
    // Also over a record that is already there (m2-phases-energy-meter D4, D5).
    let mut u = Unit::boot(unit_flash(1, Some(energy_bytes(7_000, 0, 0, true, true))));
    u.reading(true);
    u.power_uw = P16_UW;
    u.run_for(600_000);
    u.power_uw = 0;
    u.unplug();
    assert!(
        u.energy_attempts().is_empty(),
        "no energy write before the mark"
    );
    assert_eq!(
        u.flash.get(&6),
        Some(&energy_bytes(7_000, 0, 0, true, true))
    );
    u.m.image_confirmed();
    u.flush();
    assert_eq!(u.energy_attempts().len(), 1);
}

#[test]
fn energy_is_written_after_every_other_job_even_with_no_user_write_pending() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    u.power_uw = P16_UW;
    u.run_for(299_000);
    // A limits change becomes due with the energy save: the user record goes first.
    let mut s = u.m.boot_settings();
    s.permanent_ma = 10_000;
    u.m.observe_user(u.now - 29_000, &s, None, false);
    u.run_for(1_000);
    let order: Vec<RecordKey> = u.attempts.iter().map(|a| a.key).collect();
    assert_eq!(order, [RecordKey::User, RecordKey::Energy]);
}

#[test]
fn scenario_damaged_meter_record_warns_until_a_save_succeeds() {
    let mut u = Unit::boot(unit_flash(1, Some(corrupt_energy())));
    assert!(u.m.warnings().energy_meter_unreadable);
    assert_eq!(u.m.energy_meter().total_wh(), 0);
    assert!(u.m.energy_meter().importable());
    u.reading(true);
    u.power_uw = P16_UW;
    u.run_for(400_000);
    assert!(
        u.m.warnings().energy_meter_unreadable,
        "the save waits for the mark"
    );
    u.m.image_confirmed();
    u.failing.push(RecordKey::Energy);
    u.flush();
    assert_eq!(u.energy_attempts().len(), 1);
    assert!(
        u.m.warnings().energy_meter_unreadable,
        "a failed save keeps it"
    );
    u.failing.clear();
    u.run_for(ENERGY_SAVE_PERIOD_MS);
    assert!(!u.m.warnings().energy_meter_unreadable);
}

fn corrupt_energy() -> Vec<u8> {
    let mut b = energy_bytes(9_000_000, 0, 0, false, false);
    b[3] ^= 0x10;
    b
}

// ---- 2.5b: writer order and job rules ----

#[test]
fn scenario_off_during_a_meter_save() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    u.power_uw = P16_UW;
    u.run_for(299_500);
    u.now += 500;
    u.core1.count(500, P16_UW);
    let _ = u.m.observe_energy(u.now, u.now, &u.core1.c.clone(), None);
    let op = match u.m.poll_write(u.now) {
        Some(Step::Run(op)) => op,
        other => panic!("expected the periodic store, got {other:?}"),
    };
    assert_eq!(op.key(), RecordKey::Energy);
    // During the store: Off, and a session close that makes another meter save due 60 s after
    // the store's start.
    u.m.observe_user(u.now, &u.settings(Mode::Off), None, false);
    u.now += 1;
    u.core1.reading(u.now, false);
    u.now += 1;
    u.core1.reading(u.now, false);
    let _ = u.m.observe_energy(u.now, u.now, &u.core1.c.clone(), None);
    assert!(u.m.poll_write(u.now).is_none(), "one operation at a time");
    u.now += 650;
    u.complete(op);
    match u.m.poll_write(u.now) {
        Some(Step::Run(op)) => {
            assert_eq!(
                op.key(),
                RecordKey::User,
                "the Off before the queued meter save"
            );
            u.complete(op);
        }
        other => panic!("expected the Off, got {other:?}"),
    }
    assert!(stored_off(&u.flash));
    u.run_for(ENERGY_CLOSE_SAVE_MIN_SPACING_MS);
    let keys: Vec<RecordKey> = u.attempts.iter().map(|a| a.key).collect();
    assert_eq!(
        keys,
        [RecordKey::Energy, RecordKey::User, RecordKey::Energy]
    );
}

fn stored_off(flash: &Flash) -> bool {
    flash.get(&1) == Some(&user_bytes(true, 16_000, None))
}

#[test]
fn a_reset_job_is_never_replaced_by_a_periodic_save() {
    let mut u = plugged_unit(energy_bytes(1_235_000_000, 0, 0, true, false));
    u.power_uw = P16_UW;
    u.run_for(1_000);
    // A user write in flight holds the queue while the periodic save comes due.
    u.m.observe_user(u.now, &u.settings(Mode::Off), None, false);
    let user = match u.m.poll_write(u.now) {
        Some(Step::Run(op)) => op,
        other => panic!("expected the Off, got {other:?}"),
    };
    let ticket = u.m.stage_energy_reset().expect("reset staged");
    u.now += ENERGY_SAVE_PERIOD_MS;
    u.core1.count(ENERGY_SAVE_PERIOD_MS, P16_UW);
    let _ = u.m.observe_energy(u.now, u.now, &u.core1.c.clone(), None);
    u.complete(user);
    u.flush();
    let saves = u.energy_attempts();
    assert_eq!(
        value_of(saves[0]),
        (0, 0, 0, true, true),
        "the staged reset"
    );
    assert_eq!(
        u.completions,
        [Completion::UserStored, Completion::EnergyStored { ticket }]
    );
    // Then the periodic save, built from the applied meter: the energy since staging only.
    assert_eq!(saves.len(), 2);
    assert!(wh(value_of(saves[1]).0) <= 3_680 * 301 / 3_600 + 1);
}

#[test]
fn a_session_close_behind_a_queued_reset_is_saved_right_after_the_apply() {
    let mut u = plugged_unit(energy_bytes(1_235_000_000, 2_000_000, 600, true, false));
    u.run_for(1_000);
    let user_op = {
        u.m.observe_user(u.now, &u.settings(Mode::Off), None, false);
        match u.m.poll_write(u.now) {
            Some(Step::Run(op)) => op,
            other => panic!("expected the Off, got {other:?}"),
        }
    };
    let ticket = u.m.stage_energy_reset().expect("reset staged");
    // The vehicle leaves while the reset waits behind the Off: the close comes now, once.
    u.now += 1;
    u.core1.reading(u.now, false);
    u.now += 1;
    u.core1.reading(u.now, false);
    let obs = u.m.observe_energy(u.now, u.now, &u.core1.c.clone(), None);
    assert!(obs.closed.is_some());
    u.now += 10;
    u.complete(user_op);
    u.flush();
    assert!(u.completions.contains(&Completion::EnergyStored { ticket }));
    let saves = u.energy_attempts();
    assert_eq!(saves.len(), 2, "the reset, then the close save at once");
    assert_eq!(value_of(saves[0]), (0, 0, 0, true, true));
    assert_eq!(value_of(saves[1]), (0, 0, 0, false, true));
    assert_eq!(saves[1].at_ms, saves[0].at_ms, "not 300 s later");
}

#[derive(Clone, Debug)]
enum Act {
    Charge(u64),
    Plug(bool),
    Reset,
    Import(u64),
    /// Start the next operation and leave it in flight.
    Start,
    /// Complete the operation in flight (ok or failed).
    Finish(bool),
    Off(bool),
}

fn act() -> impl Strategy<Value = Act> {
    prop_oneof![
        4 => (1u64..=400_000).prop_map(Act::Charge),
        2 => any::<bool>().prop_map(Act::Plug),
        2 => Just(Act::Reset),
        2 => (1_000_000u64..=2_000_000).prop_map(Act::Import),
        3 => Just(Act::Start),
        3 => any::<bool>().prop_map(Act::Finish),
        1 => any::<bool>().prop_map(Act::Off),
    ]
}

/// The staged record of an applied job and the counters' energy when it was staged.
#[derive(Clone, Copy, Debug)]
struct Applied {
    total_mwh: u64,
    staged_at_nj: u64,
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    /// "A value read before an applied reset or import is never stored after it" (2.5b), and the
    /// stored total never decreases between them.
    #[test]
    fn a_value_read_before_an_applied_reset_or_import_is_never_stored_after_it(
        acts in prop::collection::vec(act(), 1..60),
    ) {
        let mut u = plugged_unit(energy_bytes(50_000_000, 0, 0, true, true));
        u.power_uw = P16_UW;
        let mut in_flight: Option<Op> = None;
        // Staged job: ticket, staged total, energy counted at staging.
        let mut staged: Option<(EnergyTicket, u64, u64)> = None;
        let mut applied: Option<Applied> = None;
        let mut last_stored_total: Option<u64> = None;
        for a in acts {
            match a {
                Act::Charge(ms) => {
                    let end = u.now + ms;
                    while u.now < end {
                        let dt = SNAPSHOT_MS.min(end - u.now);
                        u.now += dt;
                        if u.core1.c.presence == Some(true) {
                            u.core1.count(dt, P16_UW);
                        }
                        let _ = u.m.observe_energy(u.now, u.now, &u.core1.c.clone(), None);
                    }
                }
                Act::Plug(on) => {
                    u.now += 1;
                    u.core1.reading(u.now, on);
                    let _ = u.m.observe_energy(u.now, u.now, &u.core1.c.clone(), None);
                }
                Act::Reset => {
                    if let Ok(t) = u.m.stage_energy_reset() {
                        staged = Some((t, 0, u.core1.c.energy_nj));
                    }
                }
                Act::Import(gu_wh) => {
                    let at = u.m.energy_meter().last_reading_at_ms().unwrap_or(0).saturating_sub(1);
                    let session = u.m.energy_meter().session_wh();
                    let open = u.m.energy_meter().session_open();
                    if let Ok(t) = u.m.stage_energy_import(gu_wh, gu_wh, at) {
                        // The staged record's total: `$GU` × 1 phase + the open session (in mWh,
                        // at least the Wh shown).
                        let min_total = gu_wh * 1000 + if open { session * 1000 } else { 0 };
                        staged = Some((t, min_total, u.core1.c.energy_nj));
                    }
                }
                Act::Off(off) => {
                    let mode = if off { Mode::Off } else { Mode::Normal };
                    u.m.observe_user(u.now, &u.settings(mode), None, false);
                }
                Act::Start => {
                    if in_flight.is_none() {
                        loop {
                            match u.m.poll_write(u.now) {
                                Some(Step::History(op)) => panic!("no history here: {op:?}"),
                                Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
                                Some(Step::Report(c)) => u.completions.push(c),
                                Some(Step::Run(op)) => {
                                    in_flight = Some(op);
                                    break;
                                }
                                None => break,
                            }
                        }
                    }
                }
                Act::Finish(ok) => {
                    let Some(op) = in_flight.take() else { continue };
                    if !ok {
                        u.failing.push(op.key());
                    }
                    let before = u.completions.len();
                    u.complete(op);
                    u.failing.clear();
                    let attempt = u.attempts.last().expect("an attempt").clone();
                    if attempt.key == RecordKey::Energy && attempt.ok {
                        let (total, ..) = value_of(&attempt);
                        let job_done = u.completions[before..]
                            .iter()
                            .any(|c| matches!(c, Completion::EnergyStored { .. }));
                        if job_done {
                            let (_, min_total, at_nj) = staged.take().expect("a staged job");
                            prop_assert!(total >= min_total);
                            applied = Some(Applied { total_mwh: total, staged_at_nj: at_nj });
                        } else {
                            if let Some(ap) = applied {
                                // Built from the applied meter: the staged total plus at most the
                                // energy counted since staging.
                                let since_mwh =
                                    (u.core1.c.energy_nj - ap.staged_at_nj) / NJ_PER_MWH;
                                prop_assert!(total >= ap.total_mwh, "{total} < {}", ap.total_mwh);
                                prop_assert!(
                                    total <= ap.total_mwh + since_mwh,
                                    "{total} > {} + {since_mwh}",
                                    ap.total_mwh
                                );
                            }
                            if let Some(prev) = last_stored_total {
                                prop_assert!(total >= prev, "periodic total went back");
                            }
                        }
                        last_stored_total = Some(total);
                    }
                    if u.completions[before..]
                        .iter()
                        .any(|c| matches!(c, Completion::EnergyRefused { .. }))
                    {
                        staged = None;
                    }
                }
            }
        }
    }
}

// ---- 2.6: reset and import ----

#[test]
fn scenario_reset() {
    let mut u = plugged_unit(energy_bytes(1_235_000_000, 2_000_000, 600, true, false));
    assert!(!u.m.energy_meter().importable());
    let ticket = u.m.stage_energy_reset().expect("staged");
    u.flush();
    assert_eq!(u.completions, [Completion::EnergyStored { ticket }]);
    assert_eq!(u.stored_energy(), Some((0, 0, 0, true, true)));
    let meter = u.m.energy_meter();
    assert_eq!(meter.total_wh(), 0);
    assert_eq!(meter.session_wh(), 0);
    assert!(meter.session_open(), "whether a session is open is kept");
    assert!(meter.importable(), "an import is allowed again");
}

#[test]
fn scenario_reset_not_saved() {
    let mut u = plugged_unit(energy_bytes(1_235_000_000, 2_000_000, 600, true, false));
    u.failing.push(RecordKey::Energy);
    let ticket = u.m.stage_energy_reset().expect("staged");
    u.flush();
    assert_eq!(u.completions, [Completion::EnergyRefused { ticket }]);
    assert_eq!(u.m.energy_meter().total_wh(), 1_235_000);
    assert!(!u.m.energy_meter().importable());
    assert_eq!(
        u.stored_energy(),
        Some((1_235_000_000, 2_000_000, 600, true, false))
    );
    // Not busy any more: a new reset can be staged.
    u.failing.clear();
    assert!(u.m.stage_energy_reset().is_ok());
}

/// `$GU` answered at `at_ms`, then one status reading later than it (D7).
fn gu_then_reading(u: &mut Unit, raw: bool) -> u64 {
    u.now += 5;
    let at = u.now;
    u.reading(raw);
    at
}

#[test]
fn scenario_three_phase_import_during_a_session() {
    let mut u = Unit::marked(unit_flash(
        3,
        Some(energy_bytes(0, 2_000_000, 3_600, true, true)),
    ));
    u.reading(true);
    assert_eq!(u.m.installer_phases(), 3);
    let at = gu_then_reading(&mut u, true);
    let ticket =
        u.m.stage_energy_import(400_000, 400_000, at)
            .expect("import staged");
    u.flush();
    assert_eq!(u.completions, [Completion::EnergyStored { ticket }]);
    assert_eq!(u.m.energy_meter().total_wh(), 1_202_000);
    assert_eq!(
        u.stored_energy(),
        Some((1_202_000_000, 2_000_000, 3_600, true, false))
    );
    let at = gu_then_reading(&mut u, true);
    assert_eq!(
        u.m.stage_energy_import(400_000, 400_000, at),
        Err(EnergyStageError::NotImportable),
        "a second import is refused until a reset"
    );
    u.m.stage_energy_reset().expect("reset");
    u.flush();
    let at = gu_then_reading(&mut u, true);
    assert!(u.m.stage_energy_import(400_000, 400_000, at).is_ok());
}

#[test]
fn scenario_import_after_weeks_of_use() {
    let mut u = Unit::marked(unit_flash(
        1,
        Some(energy_bytes(80_000_000, 12_000_000, 3_600, false, true)),
    ));
    u.reading(false);
    u.reading(false);
    let at = gu_then_reading(&mut u, false);
    u.m.stage_energy_import(395_000, 395_000, at)
        .expect("import staged");
    u.flush();
    assert_eq!(u.m.energy_meter().total_wh(), 395_000);
    assert_eq!(u.stored_energy().map(|e| e.0), Some(395_000_000));
}

#[test]
fn scenario_controller_total_changed() {
    let mut u = plugged_unit(energy_bytes(80_000_000, 0, 0, true, true));
    let at = gu_then_reading(&mut u, true);
    assert_eq!(
        u.m.stage_energy_import(400_000, 400_500, at),
        Err(EnergyStageError::ControllerTotalChanged)
    );
    u.flush();
    assert!(u.energy_attempts().is_empty());
    assert_eq!(u.m.energy_meter().total_wh(), 80_000);
}

#[test]
fn scenario_import_while_the_vehicle_is_being_unplugged() {
    let mut u = plugged_unit(energy_bytes(80_000_000, 1_000_000, 60, true, true));
    // One reading without a vehicle, after the `$GU` answer: the session has not closed yet.
    let at = gu_then_reading(&mut u, false);
    assert!(u.m.energy_meter().session_open());
    assert_eq!(
        u.m.stage_energy_import(400_000, 400_000, at),
        Err(EnergyStageError::SessionChanging)
    );
    u.flush();
    assert!(u.energy_attempts().is_empty());
    assert_eq!(u.m.energy_meter().total_wh(), 80_000);
}

#[test]
fn an_import_waits_for_a_reading_after_the_gu_answer() {
    let mut u = plugged_unit(energy_bytes(80_000_000, 0, 0, true, true));
    u.now += 5;
    let at = u.now;
    // No reading since the answer: wait (the API retries after each observation).
    assert_eq!(
        u.m.stage_energy_import(400_000, 400_000, at),
        Err(EnergyStageError::AwaitingReading)
    );
    u.run_for(1_000);
    assert_eq!(
        u.m.stage_energy_import(400_000, 400_000, at),
        Err(EnergyStageError::AwaitingReading),
        "snapshots without a new status reading do not count"
    );
    u.reading(true);
    assert!(u.m.stage_energy_import(400_000, 400_000, at).is_ok());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    /// "A status reading taken before the `$GU` answer never passes the import check" (D7).
    #[test]
    fn a_status_reading_before_the_gu_answer_never_passes_the_import_check(
        reading_at in 1u64..10_000,
        gu_at in 0u64..10_000,
        plugged in any::<bool>(),
    ) {
        let mut u = Unit::marked(unit_flash(1, Some(energy_bytes(0, 0, 0, plugged, true))));
        u.core1.reading(reading_at, plugged);
        u.core1.reading(reading_at, plugged);
        u.now = reading_at;
        let _ = u.m.observe_energy(u.now, u.now, &u.core1.c.clone(), None);
        let r = u.m.stage_energy_import(1_000, 1_000, gu_at);
        if reading_at <= gu_at {
            prop_assert_eq!(r, Err(EnergyStageError::AwaitingReading));
        } else {
            prop_assert!(r.is_ok(), "{:?}", r);
        }
    }
}

#[test]
fn reset_and_import_are_refused_before_the_mark() {
    let mut u = Unit::boot(unit_flash(1, Some(energy_bytes(0, 0, 0, true, true))));
    u.reading(true);
    let at = gu_then_reading(&mut u, true);
    assert_eq!(
        u.m.stage_energy_reset(),
        Err(EnergyStageError::ImageNotConfirmed)
    );
    assert_eq!(
        u.m.stage_energy_import(1_000, 1_000, at),
        Err(EnergyStageError::ImageNotConfirmed)
    );
    u.flush();
    assert!(u.energy_attempts().is_empty());
}

#[test]
fn a_second_reset_or_import_is_busy_while_one_is_pending() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    u.m.stage_energy_reset().expect("staged");
    let at = gu_then_reading(&mut u, true);
    // `reading` ran the queue: stage again and keep it in flight.
    u.m.stage_energy_reset().expect("staged again");
    let op = match u.m.poll_write(u.now) {
        Some(Step::Run(op)) => op,
        other => panic!("expected the reset store, got {other:?}"),
    };
    assert_eq!(u.m.stage_energy_reset(), Err(EnergyStageError::Busy));
    assert_eq!(
        u.m.stage_energy_import(1_000, 1_000, at),
        Err(EnergyStageError::Busy)
    );
    u.complete(op);
    assert!(u.m.stage_energy_reset().is_ok());
}

#[test]
fn a_dropped_client_does_not_cancel_the_job_and_its_completion_comes_once() {
    let mut u = plugged_unit(energy_bytes(1_235_000_000, 0, 0, true, false));
    // The handler stages, then its client goes away: nobody waits for the ticket.
    let ticket = u.m.stage_energy_reset().expect("staged");
    u.run_for(ENERGY_SAVE_PERIOD_MS * 2);
    let reported: Vec<&Completion> = u
        .completions
        .iter()
        .filter(|c| {
            matches!(
                c,
                Completion::EnergyStored { .. } | Completion::EnergyRefused { .. }
            )
        })
        .collect();
    assert_eq!(reported, [&Completion::EnergyStored { ticket }]);
    assert_eq!(u.m.energy_meter().total_wh(), 0);
}

#[test]
fn a_factory_reset_reports_one_dropped_job_per_kind_energy_included() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    let installer = u.m.stage_installer(u.now, 20_000, 1).expect("installer");
    let input = config::SystemInput {
        nominal_voltage_mv: 230_000,
        hostname: "garage",
        wifi_ssid: "",
        wifi_psk: "",
        sntp_server: "",
        extra_host_names: &[],
    };
    u.m.stage_system(config::validate_system(&input).expect("valid"))
        .expect("system");
    u.m.stage_credentials(config::Credentials {
        installer_pin: config::PinRecord {
            alg: 1,
            iterations: 10_000,
            salt: [1; 16],
            hash: [2; 32],
        },
        open_pages: config::Pages::DEFAULT,
    })
    .expect("credentials");
    u.m.stage_provisioning(config::Secret::from_bytes(b"password1").expect("psk"))
        .expect("provisioning");
    let energy = u.m.stage_energy_reset().expect("energy");
    u.m.factory_reset(u.now);
    let mut reports = Vec::new();
    while let Some(Step::Report(c)) = u.m.poll_write(u.now) {
        reports.push(c);
    }
    assert_eq!(
        reports,
        [
            Completion::InstallerRefused {
                ticket: installer,
                max_ma: 20_000
            },
            Completion::SystemRefused,
            Completion::CredentialsRefused,
            Completion::ProvisioningRefused,
            Completion::EnergyRefused { ticket: energy },
        ]
    );
}

// ---- 2.7: factory reset ----

#[test]
fn scenario_factory_reset_during_a_charge() {
    let mut u = plugged_unit(energy_bytes(5_000_000, 0, 0, true, false));
    u.power_uw = P16_UW;
    u.run_for(200_000);
    u.unplug(); // a close save is due, and saved
    u.reading(true);
    u.run_for(100_000);
    let before = u.attempts.len();
    let total = u.m.energy_meter().total_wh();
    assert!(u.m.energy_save_pending(), "unsaved values");
    u.m.observe_user(u.now, &u.settings(Mode::Off), None, false);
    u.m.factory_reset(u.now);
    // Observations are ignored from now on, and nothing is flushed.
    u.run_for(400_000);
    u.unplug();
    assert!(!u.m.flush_energy(u.now));
    assert_eq!(u.m.energy_meter().total_wh(), total);
    let during: Vec<(RecordKey, bool)> = u.attempts[before..]
        .iter()
        .map(|a| (a.key, a.bytes.is_some()))
        .collect();
    let mut expected = vec![(RecordKey::User, true)];
    expected.extend(RESET_ORDER.iter().map(|k| (*k, false)));
    assert_eq!(during, expected, "Off, then the erases; no meter save");
    assert!(u.m.reset_complete());
    assert!(!u.flash.contains_key(&6), "the energy record stays erased");
}

#[test]
fn scenario_meter_erased_by_the_reset() {
    let mut u = plugged_unit(energy_bytes(1_235_000_000, 0, 0, true, false));
    assert_eq!(u.m.energy_meter().total_wh(), 1_235_000);
    u.m.factory_reset(u.now);
    u.flush();
    assert!(u.m.reset_complete());
    let after = Unit::boot(u.flash.clone());
    assert_eq!(after.m.energy_meter().total_wh(), 0);
    assert!(!after.m.warnings().energy_meter_unreadable);
    assert!(after.flash.is_empty(), "no record exists");
}

#[test]
fn the_erase_order_starts_with_the_meter() {
    assert_eq!(
        RESET_ORDER,
        [
            RecordKey::Energy,
            RecordKey::Installer,
            RecordKey::User,
            RecordKey::System,
            RecordKey::Mqtt,
            RecordKey::Vehicle,
            RecordKey::Rfid,
            RecordKey::InputToken,
            RecordKey::Provisioning,
            RecordKey::Credentials,
        ]
    );
}

#[test]
fn a_factory_reset_does_not_reschedule_a_meter_store_in_flight() {
    let mut u = plugged_unit(energy_bytes(0, 0, 0, true, true));
    u.power_uw = P16_UW;
    u.run_for(299_500);
    u.now += 500;
    u.core1.count(500, P16_UW);
    let _ = u.m.observe_energy(u.now, u.now, &u.core1.c.clone(), None);
    let op = match u.m.poll_write(u.now) {
        Some(Step::Run(op)) => op,
        other => panic!("expected the periodic store, got {other:?}"),
    };
    u.m.factory_reset(u.now);
    u.failing.push(RecordKey::Energy);
    u.complete(op);
    u.failing.clear();
    u.flush();
    let energy_writes = u.energy_attempts().len();
    assert_eq!(energy_writes, 1, "the failed store is not retried");
    assert!(u.m.reset_complete());
}

#[test]
fn a_reset_job_in_flight_completes_through_a_factory_reset() {
    let mut u = plugged_unit(energy_bytes(1_235_000_000, 0, 0, true, false));
    let ticket = u.m.stage_energy_reset().expect("staged");
    let op = match u.m.poll_write(u.now) {
        Some(Step::Run(op)) => op,
        other => panic!("expected the reset store, got {other:?}"),
    };
    u.m.factory_reset(u.now);
    u.complete(op);
    u.flush();
    let energy: Vec<&Completion> = u
        .completions
        .iter()
        .filter(|c| {
            matches!(
                c,
                Completion::EnergyStored { .. } | Completion::EnergyRefused { .. }
            )
        })
        .collect();
    assert_eq!(
        energy,
        [&Completion::EnergyStored { ticket }],
        "one completion"
    );
    assert!(u.m.reset_complete());
    // The meter erase comes after the staged store, and no meter is left.
    let keys: Vec<bool> = u
        .attempts
        .iter()
        .filter(|a| a.key == RecordKey::Energy)
        .map(|a| a.bytes.is_some())
        .collect();
    assert_eq!(keys, [true, false], "the store, then the erase");
    assert!(!u.flash.contains_key(&6));
}
