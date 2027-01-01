//! `ota_plan::Stepper` (change `m1-ota`, task 2.3, design D2 "unconditional fallback", D6
//! "Priority"): a due configuration `Op` always runs before the next flash call of an update, and
//! the restart is requested at switch + 3000 ms whatever the client does. L1.
//!
//! The simulation drives the real `Stepper` and the real `config::ConfigManager` on a virtual
//! clock, with the costs of the flash owner (`firmware/esp32/src/flash.rs`, m1-firmware-integration
//! D7) modelled per call:
//! - a write or an erase waits for [`SPACING_MS`] after the previous write or erase ended, then
//!   for a control turn, taken at its bound [`TURN_WAIT_MS`] every time (the worst case), then runs;
//! - a read-back is neither spaced nor preceded by a turn wait (D6, architecture re-pass A2);
//! - an erase takes 54 ms (53.9 ms, the worst measured on silicon, L3) or 400 ms (a datasheet-class
//!   worst case, unverified for these chips; with a collecting Off store it is a would-breach row
//!   that L3 must exclude, see `scenario_off_during_an_update`);
//! - a configuration store is either a plain store, 3 calls through the same path (L1 `wear.rs`),
//!   or the measured worst Off store: an Off whose own store collected was stored ≤ 658 ms after
//!   its POST at L2 (m1-firmware-integration D7). That figure is added after the first call's
//!   spacing and turn wait, so the model is pessimistic.
//!
//! The Off is "staged" when the control turn applied it and published the snapshot; the `config`
//! task observes it at its next call boundary (or at once when idle), as the glue does.
//! Oracles: the times and the order of the calls in the trace, the manager's own
//! `user_write_due`, and the decoded mode of the stored user record.

use config::{decode_user, ConfigManager, OpResult, RecordKey, Step};
use evse_core::charger::{Mode, UserSettings};
use nvs_map::{
    switch_ops, Op, OpKind, OtaAction, OtaLayout, OtaPlan, OtaProgress, OtaScan, OtaStepError,
    OtaStepper, OTA_ENTRY_LEN, OTA_OPS_PER_SECTOR, RESTART_AFTER_SWITCH_MS,
};
use proptest::prelude::*;

const SECTOR: u32 = 4096;
/// `flash::SPACING` and `flash::TURN_WAIT`.
const SPACING_MS: u64 = 20;
const TURN_WAIT_MS: u64 = 100;
/// One 1 KiB program (D6 estimate, ≈ 3 ms) and one 1 KiB read under the hold.
const WRITE_MS: u64 = 3;
const READ_MS: u64 = 1;
/// Receiving the next 4 KiB through the 1 KB TCP window (D6: 20–40 ms).
const RECEIVE_MS: u64 = 30;
/// The D5 fresh `$GS` before the switch (bounded by 1000 ms; a nominal round trip here).
const STATUS_MS: u64 = 50;
const ERASE_MEASURED_MS: u64 = 54;
const ERASE_WORST_MS: u64 = 400;
/// L2: an Off whose own store collected was stored ≤ 658 ms after its POST.
const OFF_STORE_MEASURED_MS: u64 = 658;
/// The restart's own wait for a due user write (`restart::RESTART_WAIT_MS`).
const RESTART_WAIT_MS: u64 = 10_000;
/// m1-config D6: an Off is stored within 1000 ms.
const OFF_BOUND_MS: u64 = 1000;

fn table_entry(kind: u8, subtype: u8, offset: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[..2].copy_from_slice(&0x50AAu16.to_le_bytes());
    e[2] = kind;
    e[3] = subtype;
    e[4..8].copy_from_slice(&offset.to_le_bytes());
    e[8..12].copy_from_slice(&size.to_le_bytes());
    e
}

/// The 4 MB layout: `nvs` 0x9000, `otadata` 0xe000, `app0` 0x10000, `app1` 0x1f0000.
fn layout() -> OtaLayout {
    let mut scan = OtaScan::new();
    for e in [
        table_entry(1, 2, 0x9000, 0x5000),
        table_entry(1, 0, 0xe000, 0x2000),
        table_entry(0, 0x10, 0x10000, 0x1e0000),
        table_entry(0, 0x11, 0x1f0000, 0x1e0000),
    ] {
        assert!(scan.add(&e));
    }
    scan.layout().expect("ota layout")
}

fn plan(image_len: u32) -> OtaPlan {
    OtaPlan::new(&layout(), 1, 0x10000, image_len).expect("plan")
}

fn switch() -> [Op; 3] {
    switch_ops(&layout(), 1, OTA_ENTRY_LEN as u32)
}

fn settings(mode: Mode) -> UserSettings {
    UserSettings {
        mode,
        permanent_ma: 16_000,
        temporary: None,
    }
}

/// A manager whose stored user record is Normal, with nothing due.
fn manager() -> ConfigManager {
    let mut m = ConfigManager::load(&[], [0xa1, 0xb2, 0xc3]);
    m.observe_user(0, &settings(Mode::Normal), None, false);
    while let Some(step) = m.poll_write(0) {
        if let Step::Run(op) = step {
            m.done(0, op.key(), OpResult::unlatched(true));
        }
    }
    assert!(!m.user_write_due(0));
    m
}

#[derive(Clone, Copy, Debug)]
enum StoreCost {
    /// That many write calls through the D7 path.
    Calls(u32),
    /// The first call's spacing and turn wait, then this long.
    Measured(u64),
}

#[derive(Clone, Copy, Debug)]
struct Costs {
    erase_ms: u64,
    store: StoreCost,
}

#[derive(Clone, Copy, Debug)]
struct Call {
    op: Op,
    otadata: bool,
    /// When the `config` task started it, when it reached the flash (after the spacing and the
    /// turn wait), and when it ended.
    start: u64,
    end: u64,
}

#[derive(Clone, Copy, Debug)]
struct Store {
    mode: Option<Mode>,
    start: u64,
    /// The first program of the store, after its spacing and turn wait.
    program: u64,
    end: u64,
}

#[derive(Default, Debug)]
struct Outcome {
    calls: Vec<Call>,
    stores: Vec<Store>,
    switched_at: Option<u64>,
    /// The stepper's `RequestRestart`, and the first restart request (token or stepper).
    stepper_restart: Option<u64>,
    reset_at: Option<u64>,
    /// `user_write_due` at the reset.
    user_due_at_reset: bool,
}

struct Sim {
    now: u64,
    last_end: Option<u64>,
    costs: Costs,
    m: ConfigManager,
    st: OtaStepper,
    plan: OtaPlan,
    image_len: u32,
    off_at: Option<u64>,
    off_seen: bool,
    feed_at: Option<u64>,
    fed: u32,
    switch_at: Option<u64>,
    /// The restart token's request, relative to the switch (`None`: the client never reads the
    /// 202 and the HTTP future is wedged, so only the fallback requests it).
    token_after_switch: Option<u64>,
    restart_req: Option<u64>,
    out: Outcome,
}

impl Sim {
    fn new(image_len: u32, costs: Costs, off_at: Option<u64>) -> Self {
        let plan = plan(image_len);
        Sim {
            now: 0,
            last_end: None,
            costs,
            m: manager(),
            st: OtaStepper::new(plan),
            plan,
            image_len,
            off_at,
            off_seen: false,
            feed_at: Some(0),
            fed: 0,
            switch_at: None,
            token_after_switch: None,
            restart_req: None,
            out: Outcome::default(),
        }
    }

    /// A write or erase through the flash owner: (reached the flash, ended).
    fn spaced(&mut self, dur: u64) -> (u64, u64) {
        let start = self
            .last_end
            .map_or(self.now, |e| self.now.max(e + SPACING_MS));
        let program = start + TURN_WAIT_MS;
        let end = program + dur;
        self.last_end = Some(end);
        self.now = end;
        (program, end)
    }

    fn token_at(&self) -> Option<u64> {
        Some(self.out.switched_at? + self.token_after_switch?)
    }

    fn ota(&mut self, op: Op, otadata: bool) {
        let start = self.now;
        match op.kind {
            OpKind::Erase => {
                self.spaced(self.costs.erase_ms);
            }
            OpKind::Write => {
                self.spaced(WRITE_MS);
            }
            OpKind::ReadBack => self.now += READ_MS,
        }
        let end = self.now;
        self.out.calls.push(Call {
            op,
            otadata,
            start,
            end,
        });
        match self.st.done(self.now, true).expect("a call in flight") {
            OtaProgress::Continue => {}
            OtaProgress::SectorDone if self.st.is_written() => {
                self.switch_at = Some(self.now + STATUS_MS)
            }
            OtaProgress::SectorDone => self.feed_at = Some(self.now + RECEIVE_MS),
            OtaProgress::Switched => self.out.switched_at = Some(self.now),
            OtaProgress::Failed
            | OtaProgress::Restoring
            | OtaProgress::Restored
            | OtaProgress::Unrestored => panic!("no call fails here"),
        }
    }

    fn store(&mut self, op: config::Op) {
        let key = op.key();
        let mode = match &op {
            config::Op::Write {
                key: RecordKey::User,
                bytes,
            } => Some(decode_user(bytes).expect("a user record").mode),
            _ => None,
        };
        let start = self.now;
        let (program, end) = match self.costs.store {
            StoreCost::Calls(n) => {
                let (program, _) = self.spaced(WRITE_MS);
                for _ in 1..n {
                    self.spaced(WRITE_MS);
                }
                (program, self.now)
            }
            StoreCost::Measured(ms) => {
                let (program, _) = self.spaced(0);
                self.now = program + ms;
                self.last_end = Some(self.now);
                (program, self.now)
            }
        };
        self.m.done(self.now, key, OpResult::unlatched(true));
        self.out.stores.push(Store {
            mode,
            start,
            program,
            end,
        });
    }

    /// The `config` task's loop around the stepper, and the restart service.
    fn run(mut self) -> Outcome {
        for _ in 0..100_000 {
            // Inputs at `now`: the observation first, as the glue does before each `next`.
            if !self.off_seen && self.off_at.is_some_and(|t| t <= self.now) {
                self.m
                    .observe_user(self.now, &settings(Mode::Off), None, false);
                self.off_seen = true;
            }
            if self.feed_at.is_some_and(|t| t <= self.now) {
                self.feed_at = None;
                let first = self.fed * SECTOR;
                let len = (self.image_len - first).min(SECTOR);
                self.st
                    .feed(self.plan.range().start + first, len)
                    .expect("the next sector");
                self.fed += 1;
            }
            if self.switch_at.is_some_and(|t| t <= self.now) {
                self.switch_at = None;
                self.st.begin_switch(switch()).expect("written");
            }
            if self.token_at().is_some_and(|t| t <= self.now) {
                self.restart_req.get_or_insert(self.now);
            }
            // The restart service: no store in flight here (calls are sequential), so it resets
            // once no user write is due, or at its bound.
            if let Some(r) = self.restart_req {
                let due = self.m.user_write_due(self.now);
                if !due || self.now >= r + RESTART_WAIT_MS {
                    self.out.reset_at = Some(self.now.min(r + RESTART_WAIT_MS));
                    self.out.user_due_at_reset = due;
                    return self.out;
                }
            }
            let config_due = self.m.next_deadline_ms().is_some_and(|d| d <= self.now);
            match self.st.next(self.now, config_due) {
                OtaAction::Config => match self.m.poll_write(self.now) {
                    Some(Step::History(op)) => panic!("no history here: {op:?}"),
                    Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
                    Some(Step::Run(op)) => self.store(op),
                    Some(Step::Report(_)) => {}
                    None => panic!("due without a step at {}", self.now),
                },
                OtaAction::Slot(op) => {
                    assert!(!config_due);
                    assert!(self.plan.range().contains(&op.offset));
                    self.ota(op, false)
                }
                OtaAction::Switch(op) => {
                    assert!(!config_due);
                    self.ota(op, true)
                }
                OtaAction::Restore(op) => panic!("no switch call fails here: {op:?}"),
                OtaAction::RequestRestart => {
                    assert!(self.out.stepper_restart.is_none(), "requested once");
                    self.out.stepper_restart = Some(self.now);
                    self.restart_req.get_or_insert(self.now);
                }
                OtaAction::Idle { wake_at_ms } => {
                    let wakes = [
                        self.feed_at,
                        self.switch_at,
                        self.off_at.filter(|_| !self.off_seen),
                        wake_at_ms,
                        self.token_at(),
                        self.m.next_deadline_ms(),
                    ];
                    match wakes.into_iter().flatten().filter(|&t| t > self.now).min() {
                        Some(t) => self.now = t,
                        None => return self.out,
                    }
                }
            }
        }
        panic!("the simulation did not settle");
    }
}

/// The calls of an update, in order: every slot op of the plan, then the switch.
fn expected_calls(image_len: u32) -> Vec<Op> {
    let p = plan(image_len);
    p.ops().chain(switch()).collect()
}

fn off_store(out: &Outcome) -> Store {
    let offs: Vec<&Store> = out
        .stores
        .iter()
        .filter(|s| s.mode == Some(Mode::Off))
        .collect();
    assert_eq!(offs.len(), 1, "one Off store: {:?}", out.stores);
    *offs[0]
}

/// Staging times covering every call boundary and the inside of every call of a run without
/// an Off: its start, just after it, its middle, its last millisecond, its end; and the idle
/// gaps between calls.
fn staging_times(calls: &[Call]) -> Vec<u64> {
    let mut t: Vec<u64> = calls
        .iter()
        .flat_map(|c| {
            [
                c.start,
                c.start + 1,
                (c.start + c.end) / 2,
                c.end.saturating_sub(1),
                c.end,
            ]
        })
        .collect();
    t.extend(calls.windows(2).map(|w| (w[0].end + w[1].start) / 2));
    t.sort_unstable();
    t.dedup();
    t
}

const SECTORS: u32 = 3;
const IMAGE: u32 = SECTORS * SECTOR;

/// Every staging time over whole sectors: returns, per staging, (Off staged → store's first
/// program, Off staged → stored).
fn sweep(costs: Costs) -> Vec<(u64, u64, u64)> {
    let base = Sim::new(IMAGE, costs, None).run();
    assert_eq!(
        base.calls.iter().map(|c| c.op).collect::<Vec<_>>(),
        expected_calls(IMAGE)
    );
    let mut lat = vec![];
    for off_at in staging_times(&base.calls) {
        let out = Sim::new(IMAGE, costs, Some(off_at)).run();
        // The update goes on unchanged after the Off.
        assert_eq!(
            out.calls.iter().map(|c| c.op).collect::<Vec<_>>(),
            expected_calls(IMAGE),
            "Off at {off_at}"
        );
        let off = off_store(&out);
        // At most one call of the update ends after the Off was staged and before its store
        // starts: the one in flight.
        let between = out
            .calls
            .iter()
            .filter(|c| c.end > off_at && c.end <= off.start)
            .count();
        assert!(
            between <= 1,
            "Off at {off_at}: {between} calls before its store"
        );
        // And no call of the update starts between the staging and the store.
        assert!(
            !out.calls
                .iter()
                .any(|c| c.start >= off_at && c.start < off.start && c.end > off_at),
            "Off at {off_at}: a call started before its store"
        );
        lat.push((off_at, off.program - off_at, off.end - off_at));
    }
    lat
}

/// The derived bound: one write or erase call (spacing, turn wait, the erase), then the
/// store's own spacing and turn wait.
fn start_bound(erase_ms: u64) -> u64 {
    (SPACING_MS + TURN_WAIT_MS + erase_ms) + (SPACING_MS + TURN_WAIT_MS)
}

#[test]
fn off_store_starts_after_at_most_one_ota_call_plus_spacing_and_turn_wait() {
    for erase_ms in [ERASE_MEASURED_MS, ERASE_WORST_MS] {
        for store in [
            StoreCost::Calls(3),
            StoreCost::Measured(OFF_STORE_MEASURED_MS),
        ] {
            let lat = sweep(Costs { erase_ms, store });
            let worst = lat.iter().map(|l| l.1).max().unwrap();
            assert!(
                worst <= start_bound(erase_ms),
                "erase {erase_ms} ms, {store:?}: {worst} ms"
            );
            // The bound is approached: an Off staged as an erase starts waits for all of it.
            assert!(worst >= TURN_WAIT_MS + erase_ms + TURN_WAIT_MS, "{worst}");
        }
    }
}

#[test]
fn scenario_off_during_an_update() {
    // The measured costs: 54 ms erases, the measured worst Off store.
    let lat = sweep(Costs {
        erase_ms: ERASE_MEASURED_MS,
        store: StoreCost::Measured(OFF_STORE_MEASURED_MS),
    });
    let worst = lat.iter().map(|l| l.2).max().unwrap();
    assert!(worst <= OFF_BOUND_MS, "{worst} ms");
    assert!(worst <= start_bound(ERASE_MEASURED_MS) + OFF_STORE_MEASURED_MS);
    // A plain Off store, even behind a 400 ms erase.
    for erase_ms in [ERASE_MEASURED_MS, ERASE_WORST_MS] {
        let lat = sweep(Costs {
            erase_ms,
            store: StoreCost::Calls(3),
        });
        let worst = lat.iter().map(|l| l.2).max().unwrap();
        assert!(worst <= OFF_BOUND_MS, "erase {erase_ms} ms: {worst} ms");
    }
    // WOULD-BREACH, to be excluded at L3 (safety review 2.8, item 3; design D6 "Residual").
    // Behind a 400 ms erase (datasheet class, never measured on these chips), a collecting Off
    // store ends 1,277 ms after the Off was staged in this model, above the 1000 ms bound of
    // m1-config D6, whose "operation in flight" clause does not cover it. Only L3 task 6.2 (the worst sector erase observed during an update, and the Off
    // stored within 1000 ms) shows that this row does not happen; here it pins the arithmetic.
    let lat = sweep(Costs {
        erase_ms: ERASE_WORST_MS,
        store: StoreCost::Measured(OFF_STORE_MEASURED_MS),
    });
    let worst = lat.iter().map(|l| l.2).max().unwrap();
    assert!(worst <= start_bound(ERASE_WORST_MS) + OFF_STORE_MEASURED_MS);
    assert!(
        worst > OFF_BOUND_MS,
        "{worst} ms: no longer a would-breach row"
    );
}

#[test]
fn scenario_off_just_before_the_switch() {
    let costs = Costs {
        erase_ms: ERASE_MEASURED_MS,
        store: StoreCost::Measured(OFF_STORE_MEASURED_MS),
    };
    let base = Sim::new(IMAGE, costs, None).run();
    let last_sector = base.calls.len() - 3 - OTA_OPS_PER_SECTOR as usize;
    let first_switch = base.calls.iter().position(|c| c.otadata).unwrap();
    // The Off staged during each call of the last sector, and while the D5 check runs.
    let slot_end = base.calls[first_switch - 1].end;
    let times = staging_times(&base.calls[last_sector..first_switch])
        .into_iter()
        .chain([slot_end + 1, slot_end + STATUS_MS - 1]);
    for off_at in times {
        for token in [Some(100), None] {
            let mut sim = Sim::new(IMAGE, costs, Some(off_at));
            sim.token_after_switch = token;
            let out = sim.run();
            let off = off_store(&out);
            let switch_start = out.calls.iter().find(|c| c.otadata).unwrap().start;
            assert!(
                off.end <= switch_start,
                "Off at {off_at}: stored after the switch began"
            );
            assert!(off.end - off_at <= OFF_BOUND_MS);
            let reset = out.reset_at.expect("restarted");
            assert!(
                !out.user_due_at_reset,
                "the restart's wait saw a user write due"
            );
            assert!(off.end <= reset);
        }
    }
}

#[test]
fn restart_is_requested_at_switch_plus_3000_ms_even_after_the_token() {
    let costs = Costs {
        erase_ms: ERASE_MEASURED_MS,
        store: StoreCost::Calls(3),
    };
    // The client never reads the 202: only the fallback requests the restart.
    let out = Sim::new(IMAGE, costs, None).run();
    let switched = out.switched_at.unwrap();
    assert_eq!(
        out.stepper_restart,
        Some(switched + RESTART_AFTER_SWITCH_MS)
    );
    assert_eq!(out.reset_at, out.stepper_restart);

    // The stepper alone: the request does not depend on any other input.
    let mut st = switched_stepper(10_000);
    assert_eq!(
        st.next(10_001, false),
        OtaAction::Idle {
            wake_at_ms: Some(13_000)
        }
    );
    // The token requested at +100: the stepper has no such input and still requests.
    assert_eq!(st.next(10_100, true), OtaAction::Config);
    assert_eq!(
        st.next(12_999, false),
        OtaAction::Idle {
            wake_at_ms: Some(13_000)
        }
    );
    // At the deadline the request comes first, then the due store, then nothing more.
    assert_eq!(st.next(13_000, true), OtaAction::RequestRestart);
    assert_eq!(st.next(13_000, true), OtaAction::Config);
    assert_eq!(st.next(13_001, false), OtaAction::Idle { wake_at_ms: None });
    assert_eq!(st.next(20_000, true), OtaAction::Config);
    assert_eq!(st.next(20_000, false), OtaAction::Idle { wake_at_ms: None });
    // A late first look still requests.
    let mut st = switched_stepper(0);
    assert_eq!(st.next(9_999, false), OtaAction::RequestRestart);
}

/// A stepper whose switch was read back at `at_ms`.
fn switched_stepper(at_ms: u64) -> OtaStepper {
    let mut st = OtaStepper::new(plan(100));
    st.feed(0x1f0000, 100).unwrap();
    loop {
        match st.next(at_ms, false) {
            OtaAction::Slot(_) | OtaAction::Switch(_) => {
                if st.done(at_ms, true).unwrap() == OtaProgress::Switched {
                    return st;
                }
            }
            OtaAction::Idle { .. } => st.begin_switch(switch()).unwrap(),
            a => panic!("{a:?}"),
        }
    }
}

#[test]
fn scenario_off_in_the_restart_window() {
    for store in [
        StoreCost::Calls(3),
        StoreCost::Measured(OFF_STORE_MEASURED_MS),
    ] {
        let costs = Costs {
            erase_ms: ERASE_MEASURED_MS,
            store,
        };
        let switched = Sim::new(IMAGE, costs, None).run().switched_at.unwrap();
        for after in [1000, 2900] {
            // The client never reads the 202 (no token), so the fallback is the restart.
            let out = Sim::new(IMAGE, costs, Some(switched + after)).run();
            let off = off_store(&out);
            let req = out.stepper_restart.expect("requested");
            let reset = out.reset_at.expect("restarted");
            assert!(
                off.end <= reset,
                "{store:?}, +{after}: Off stored after the reset"
            );
            assert!(!out.user_due_at_reset);
            assert!(off.end - (switched + after) <= OFF_BOUND_MS);
            // At the deadline, or after the one store in flight then (the loop is sequential;
            // the restart would wait for that store anyway).
            assert!(req >= switched + RESTART_AFTER_SWITCH_MS);
            let in_flight_at_deadline = off.start < switched + RESTART_AFTER_SWITCH_MS
                && off.end > switched + RESTART_AFTER_SWITCH_MS;
            if in_flight_at_deadline {
                assert_eq!(req, off.end);
            } else {
                assert_eq!(req, switched + RESTART_AFTER_SWITCH_MS);
            }
            assert!(reset <= req + RESTART_WAIT_MS);
        }
    }
}

#[test]
fn feed_takes_only_the_next_sector_of_the_plan() {
    let image = 2 * SECTOR + 100;
    let mut st = OtaStepper::new(plan(image));
    assert_eq!(
        st.feed(0x1f0000 + SECTOR, SECTOR),
        Err(OtaStepError::Mismatch)
    );
    assert_eq!(st.feed(0x1f0000, SECTOR - 4), Err(OtaStepError::Mismatch));
    assert_eq!(st.begin_switch(switch()), Err(OtaStepError::NotReady));
    assert_eq!(st.done(0, true), Err(OtaStepError::NothingInFlight));
    st.feed(0x1f0000, SECTOR).unwrap();
    // The previous sector is not done.
    assert_eq!(
        st.feed(0x1f0000 + SECTOR, SECTOR),
        Err(OtaStepError::NotReady)
    );
    let a = st.next(0, false);
    assert!(matches!(a, OtaAction::Slot(op) if op.kind == OpKind::Erase));
    // In flight: nothing else is given, not even a due config Op (the caller is sequential).
    assert_eq!(st.next(0, true), OtaAction::Idle { wake_at_ms: None });
    assert_eq!(
        st.feed(0x1f0000 + SECTOR, SECTOR),
        Err(OtaStepError::NotReady)
    );
}

#[test]
fn a_failed_call_ends_the_update() {
    let mut st = OtaStepper::new(plan(SECTOR));
    st.feed(0x1f0000, SECTOR).unwrap();
    assert!(matches!(st.next(0, false), OtaAction::Slot(_)));
    assert_eq!(st.done(0, true), Ok(OtaProgress::Continue));
    assert!(matches!(st.next(0, false), OtaAction::Slot(_)));
    assert_eq!(st.done(0, false), Ok(OtaProgress::Failed));
    assert!(st.is_failed());
    assert_eq!(st.next(0, false), OtaAction::Idle { wake_at_ms: None });
    assert_eq!(st.next(0, true), OtaAction::Config);
    assert_eq!(st.feed(0x1f0000, SECTOR), Err(OtaStepError::NotReady));
    assert_eq!(st.begin_switch(switch()), Err(OtaStepError::NotReady));
    assert_eq!(st.restart_deadline_ms(), None);
}

/// A stepper whose image is written and whose switch has begun.
fn switching_stepper() -> OtaStepper {
    let mut st = OtaStepper::new(plan(100));
    st.feed(0x1f0000, 100).unwrap();
    while !st.is_written() {
        assert!(matches!(st.next(0, false), OtaAction::Slot(_)));
        st.done(0, true).unwrap();
    }
    st.begin_switch(switch()).unwrap();
    st
}

/// Runs the switch calls; the one at `fail_at` (0 erase, 1 write, 2 read-back) fails.
fn fail_switch_call(st: &mut OtaStepper, fail_at: usize) {
    for (i, want) in switch().into_iter().enumerate().take(fail_at + 1) {
        assert_eq!(st.next(10, false), OtaAction::Switch(want));
        let progress = st.done(10, i != fail_at).unwrap();
        if i == fail_at {
            assert_eq!(progress, OtaProgress::Restoring, "call {i}");
        } else {
            assert_eq!(progress, OtaProgress::Continue);
        }
    }
}

/// The restore: the erase of the inactive `otadata` sector again, then a read-back of the entry.
fn restore_calls() -> [Op; 2] {
    let [erase, _, read_back] = switch();
    [erase, read_back]
}

/// Safety review 2.8, item 1: once the switch erase has begun, a failed call (the erase, the
/// write, or the read-back after a write that took) may leave a CRC-good entry for the new image
/// in the inactive sector. The sector is erased again and read back blank: nothing switched, no
/// restart, and the latch may be released.
#[test]
fn scenario_switch_write_fails_after_the_otadata_erase() {
    for fail_at in 0..3 {
        let mut st = switching_stepper();
        fail_switch_call(&mut st, fail_at);
        let [erase, read_back] = restore_calls();
        assert_eq!(erase.kind, OpKind::Erase);
        assert_eq!(
            (read_back.kind, read_back.len),
            (OpKind::ReadBack, OTA_ENTRY_LEN as u32)
        );
        // A due config Op still comes first, as before any flash call of the update.
        assert_eq!(st.next(20, true), OtaAction::Config);
        assert_eq!(st.next(20, false), OtaAction::Restore(erase));
        assert_eq!(st.done(20, true), Ok(OtaProgress::Continue));
        assert_eq!(st.next(30, false), OtaAction::Restore(read_back));
        assert_eq!(st.done(30, true), Ok(OtaProgress::Restored));
        // Nothing switched: no restart, ever, and the update is over.
        assert!(st.is_failed());
        assert_eq!(st.restart_deadline_ms(), None);
        assert_eq!(
            st.next(100_000, false),
            OtaAction::Idle { wake_at_ms: None }
        );
        assert_eq!(st.begin_switch(switch()), Err(OtaStepError::NotReady));
    }
}

/// Safety review 2.8, item 1: the restore fails too (its erase, or a read-back that is not blank),
/// so the inactive sector may still select the new image. Counted as switched, with the restart
/// requested at once rather than at some unplanned later moment.
#[test]
fn scenario_restore_of_otadata_fails() {
    for fail_at in 0..3 {
        for restore_fail_at in 0..2 {
            let mut st = switching_stepper();
            fail_switch_call(&mut st, fail_at);
            let restore = restore_calls();
            for (i, want) in restore.into_iter().enumerate().take(restore_fail_at + 1) {
                assert_eq!(st.next(40, false), OtaAction::Restore(want));
                let progress = st.done(50, i != restore_fail_at).unwrap();
                let want = if i == restore_fail_at {
                    OtaProgress::Unrestored
                } else {
                    OtaProgress::Continue
                };
                assert_eq!(progress, want);
            }
            assert!(!st.is_failed());
            assert_eq!(st.restart_deadline_ms(), Some(50));
            // At once, ahead of a due config Op (a request delays no store), then only stores.
            assert_eq!(st.next(50, true), OtaAction::RequestRestart);
            assert_eq!(st.next(50, true), OtaAction::Config);
            assert_eq!(st.next(60, false), OtaAction::Idle { wake_at_ms: None });
            assert_eq!(st.begin_switch(switch()), Err(OtaStepError::NotReady));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_000))]

    /// Whatever the image length and whenever config `Op`s fall due: a due one is always given
    /// before the next flash call, the flash calls are exactly the plan's then the switch's, in
    /// order, each slot call inside the plan's range, and the restart is requested once, at the
    /// first look at or after switch + 3000 ms.
    #[test]
    fn a_due_config_op_always_runs_before_the_next_flash_call(
        image_len in 1u32..=40_000,
        due in proptest::collection::vec(any::<bool>(), 64),
        step_ms in 1u64..400,
    ) {
        let p = plan(image_len);
        let mut st = OtaStepper::new(p);
        let mut calls = vec![];
        let mut fed = 0u32;
        let mut now = 0u64;
        let mut requested = vec![];
        let mut switched_at = None;
        let mut i = 0usize;
        while requested.is_empty() {
            prop_assert!(i < 100_000);
            let config_due = due[i % due.len()];
            i += 1;
            now += step_ms;
            match st.next(now, config_due) {
                OtaAction::Config => prop_assert!(config_due),
                OtaAction::Slot(op) => {
                    prop_assert!(!config_due);
                    prop_assert!(p.range().contains(&op.offset));
                    prop_assert!(op.offset + op.len <= p.range().end);
                    calls.push(op);
                    st.done(now, true).unwrap();
                }
                OtaAction::Restore(op) => prop_assert!(false, "nothing failed: {:?}", op),
                OtaAction::Switch(op) => {
                    prop_assert!(!config_due);
                    calls.push(op);
                    if st.done(now, true).unwrap() == OtaProgress::Switched {
                        switched_at = Some(now);
                    }
                }
                OtaAction::RequestRestart => {
                    let at = switched_at.unwrap();
                    prop_assert!(now >= at + RESTART_AFTER_SWITCH_MS);
                    prop_assert!(now < at + RESTART_AFTER_SWITCH_MS + step_ms);
                    requested.push(now);
                }
                OtaAction::Idle { wake_at_ms } => {
                    if let Some(t) = wake_at_ms {
                        prop_assert_eq!(Some(t), st.restart_deadline_ms());
                    } else if st.is_written() {
                        st.begin_switch(switch()).unwrap();
                    } else if switched_at.is_none() {
                        let first = fed * SECTOR;
                        prop_assert!(first < image_len);
                        st.feed(0x1f0000 + first, (image_len - first).min(SECTOR)).unwrap();
                        fed += 1;
                    }
                }
            }
        }
        prop_assert_eq!(calls, p.ops().chain(switch()).collect::<Vec<_>>());
        // After the request: config Ops only, never another request or flash call.
        for &d in &due {
            now += step_ms;
            let a = st.next(now, d);
            prop_assert_eq!(a, if d { OtaAction::Config } else { OtaAction::Idle { wake_at_ms: None } });
        }
    }
}
