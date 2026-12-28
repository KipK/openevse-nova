//! Tasks 4.3a and 4.3b of `m2-phases-energy-meter`: the installer energy resource, the import
//! and the reset, L1. [`Bench`] plays the glue around the real `config` manager and flash
//! writer of the installer [`Rig`]: the router and an installer session, the `$GU` slot of the
//! link (a fake port), core 0's observation of the meter and the wait for the completion. Every
//! response rendered goes through `assert_declared` and is written as a contract sample.
use api::energy::{
    render_energy, render_job, stage_reset, EnergyWait, GuAnswer, GuPoll, GuPort, GuRead,
    ImportFlow, ImportPoll, WaitPoll, BOUND_MS,
};
use api::error::ApiError;
use api::route::{Call, EnergyImport, InstallerCall};
use config::{encode, validate_installer, EnergyRecord, Record, RecordKey};
use evse_core::charger::EnergyCounters;
use proptest::prelude::*;
use rapi::link::EnergyReadError;

use crate::contract_doc::assert_declared;
use crate::installer::Rig;
use crate::samples::{error_exchange, exchange, sample, Exchange};

const ENERGY: &str = "/api/v1/installer/energy";
const IMPORT: &str = "/api/v1/installer/energy/import";
const RESET: &str = "/api/v1/installer/energy/reset";

/// The link's one `$GU` slot, as the handlers see it.
#[derive(Default)]
struct FakeGu {
    link_up: bool,
    pending: bool,
    answer: Option<GuAnswer>,
    requests: u32,
}

impl GuPort for FakeGu {
    fn request(&mut self, _now_ms: u64) -> Result<(), EnergyReadError> {
        if !self.link_up {
            return Err(EnergyReadError::LinkNotReady);
        }
        if self.pending {
            return Err(EnergyReadError::Busy);
        }
        self.pending = true;
        self.requests += 1;
        Ok(())
    }

    fn take(&mut self) -> Option<GuAnswer> {
        self.answer.take()
    }
}

impl FakeGu {
    fn answers(&mut self, result: Result<u32, EnergyReadError>, at_ms: u64) {
        self.pending = false;
        self.answer = Some(GuAnswer {
            result,
            answered_at_ms: at_ms,
        });
    }
}

struct Bench {
    rig: Rig,
    gu: FakeGu,
    counters: EnergyCounters,
}

fn record(total_wh: u64, session_wh: u64, open: bool, importable: bool) -> EnergyRecord {
    EnergyRecord {
        total_mwh: total_wh * 1000,
        session_mwh: session_wh * 1000,
        session_time_s: 3_600,
        session_open: open,
        importable,
        session_started_at_s: 0,
    }
}

impl Bench {
    /// A commissioned unit of `phases` with the saved meter `energy`, the link up.
    fn new(phases: u8, energy: Option<EnergyRecord>, marked: bool) -> Bench {
        let mut flash = Rig::bare(Some(32_000), None).flash;
        let installer = validate_installer(32_000, phases).expect("valid");
        flash.insert(
            RecordKey::Installer as u8,
            encode(&Record::Installer(installer))
                .expect("encodes")
                .to_vec(),
        );
        if let Some(e) = energy {
            flash.insert(
                RecordKey::Energy as u8,
                encode(&Record::Energy(e)).expect("encodes").to_vec(),
            );
        }
        let mut rig = Rig::boot(flash);
        rig.h.start();
        rig.h.advance(65_000);
        if marked {
            rig.config.image_confirmed();
        }
        Bench {
            rig,
            gu: FakeGu {
                link_up: true,
                ..FakeGu::default()
            },
            counters: EnergyCounters::default(),
        }
    }

    fn now(&self) -> u64 {
        self.rig.now()
    }

    /// Core 0's turn with a new status reading of core 1: the vehicle `present` (debounced) and
    /// the reading `settled`.
    fn reading(&mut self, present: bool, settled: bool) {
        self.rig.h.jump(5);
        let now = self.now();
        self.counters.presence = Some(present);
        self.counters.settled = settled;
        self.counters.reading_at_ms = Some(now);
        let _ = self
            .rig
            .config
            .observe_energy(now, now, &self.counters, None);
    }

    fn total_wh(&self) -> u64 {
        self.rig.config.energy_meter().total_wh()
    }

    /// Router, session and gate; the body is parsed after access control.
    fn import_body(&mut self, body: &str) -> Result<EnergyImport, ApiError> {
        self.rig
            .installer_call("POST", IMPORT, body, |_, call, authorized| {
                let Call::Installer(InstallerCall::ImportEnergy(gated), _) = call else {
                    panic!("not the import route")
                };
                gated.open(authorized)
            })
    }

    fn reset_body(&mut self, body: &str) -> Result<(), ApiError> {
        self.rig
            .installer_call("POST", RESET, body, |_, call, authorized| {
                let Call::Installer(InstallerCall::ResetEnergy(gated), _) = call else {
                    panic!("not the reset route")
                };
                gated.open(authorized)
            })
    }

    fn declared(&self, path: &str, case: &str, ex: Exchange) -> Exchange {
        assert_declared("POST", path, &ex);
        sample("EnergyTotal", case, &ex);
        ex
    }

    /// `GET installer/energy` with the `$GU` answer `answer` (none: silence) read `wait_ms`
    /// after the request.
    fn get_energy(
        &mut self,
        answer: Option<Result<u32, EnergyReadError>>,
        wait_ms: u64,
        case: &str,
    ) -> Exchange {
        self.rig
            .installer_call("GET", ENERGY, "", |_, call, authorized| {
                let Call::Installer(InstallerCall::GetEnergy(gated), _) = call else {
                    panic!("not the energy GET")
                };
                gated.open(authorized)
            })
            .expect("authorized");
        let now = self.now();
        let read = GuRead::start(&mut self.gu, now).ok();
        if let Some(a) = answer {
            let at = self.now();
            self.gu.answers(a, at);
        }
        self.rig.h.jump(wait_ms);
        let now = self.now();
        let total = read.and_then(|r| match r.poll(&mut self.gu, now) {
            GuPoll::Done(Ok(v)) => Some(v.total_wh),
            GuPoll::Done(Err(_)) | GuPoll::Pending => None,
        });
        let meter = self.rig.config.energy_meter();
        let ex = exchange(|b| render_energy(meter, self.rig.config.installer_phases(), total, b));
        assert_declared("GET", ENERGY, &ex);
        sample("InstallerEnergy", case, &ex);
        ex
    }

    /// Polls an import until it stages or is refused, a core-0 turn every 100 ms. The `$GU`
    /// answers with `answer` right after the request; `reading` is a status reading observed
    /// after it, at the first turn after `reading_turn`.
    fn drive_import(
        &mut self,
        confirmed_wh: u64,
        answer: Result<u32, EnergyReadError>,
        reading: Option<(bool, bool, u32)>,
    ) -> Result<(ImportFlow, api::energy::EnergyWait), ApiError> {
        let now = self.now();
        let mut flow = ImportFlow::start(&mut self.gu, now, confirmed_wh)?;
        let at = self.now();
        self.gu.answers(answer, at);
        for turn in 0..200u32 {
            if let Some((present, settled, at_turn)) = reading {
                if turn == at_turn {
                    self.reading(present, settled);
                }
            }
            self.rig.h.jump(100);
            let now = self.now();
            let Bench { rig, gu, .. } = self;
            match flow.poll(gu, &mut rig.config, rig.slots, now) {
                ImportPoll::Pending => {}
                ImportPoll::Staged(ticket) => return Ok((flow, EnergyWait::new(ticket, now))),
                ImportPoll::Refused(e) => return Err(e),
            }
        }
        panic!("the import never ended");
    }

    /// The wait for the completion; the flash writer runs after `flash_after` polls (never
    /// when `None`), succeeding or not.
    fn wait_stored(
        &mut self,
        wait: EnergyWait,
        flash: Option<(u32, bool)>,
    ) -> Result<u64, ApiError> {
        for turn in 0..200u32 {
            if let Some((after, ok)) = flash {
                if turn == after {
                    self.rig.flash_all(ok);
                }
            }
            if let WaitPoll::Done(result) = wait.poll(&self.rig.energy, self.now()) {
                return result;
            }
            self.rig.h.jump(100);
        }
        panic!("the wait never ended");
    }

    fn finish(&mut self, path: &str, case: &str, result: Result<u64, ApiError>) -> Exchange {
        let ex = exchange(|b| render_job(result, b));
        self.declared(path, case, ex)
    }
}

// ---- 4.3a: GET installer/energy ----------------------------------------------------------

#[test]
fn scenario_read_before_an_import() {
    let mut b = Bench::new(3, None, true);
    b.reading(false, true);
    let ex = b.get_energy(Some(Ok(400_000)), 200, "read");
    assert_eq!(ex.status, 200);
    assert_eq!(
        ex.body,
        r#"{"total_wh":0,"import_allowed":true,"controller_total_wh":400000,"import_wh":1200000}"#
    );
}

#[test]
fn an_open_session_is_added_to_the_import_total() {
    // The controller has not added the open session to `$GU` yet (D7).
    let mut b = Bench::new(3, Some(record(0, 2_000, true, true)), true);
    b.reading(true, true);
    let ex = b.get_energy(Some(Ok(400_000)), 0, "read_open_session");
    assert!(ex.body.contains(r#""import_wh":1202000"#), "{}", ex.body);
}

#[test]
fn scenario_link_down() {
    let mut b = Bench::new(1, Some(record(1_235_000, 0, false, false)), true);
    b.gu.link_up = false;
    let ex = b.get_energy(None, 0, "link_down");
    assert_eq!(ex.status, 200);
    assert_eq!(
        ex.body,
        r#"{"total_wh":1235000,"import_allowed":false,"controller_total_wh":null,"import_wh":null}"#
    );
    assert_eq!(b.gu.requests, 0, "no frame for a link that is down");
}

#[test]
fn a_failed_busy_or_late_read_leaves_the_fields_null() {
    let null = |ex: &Exchange| {
        assert_eq!(ex.status, 200);
        assert!(
            ex.body
                .ends_with(r#""controller_total_wh":null,"import_wh":null}"#),
            "{}",
            ex.body
        );
    };
    let mut b = Bench::new(1, None, true);
    // The controller answered with an error.
    null(&b.get_energy(Some(Err(EnergyReadError::Failed)), 0, "read_failed"));
    // No answer within the bound: the slot stays taken by the read in flight.
    null(&b.get_energy(None, BOUND_MS + 1, "read_late"));
    assert!(b.gu.pending, "the abandoned read still runs");
    // The busy slot: a second request is refused at once, and answered with nulls.
    null(&b.get_energy(None, 0, "read_busy"));
    assert_eq!(b.gu.requests, 2, "one frame per accepted request");
    // The late answer lands after the bound: it is never taken as an answer in time.
    let at = b.now() + 10;
    b.gu.answers(Ok(400_000), at);
    b.rig.h.jump(100);
    // The next request finds the slot free again and gets its own answer.
    let ex = b.get_energy(Some(Ok(395_000)), 0, "read_after_late");
    assert!(
        ex.body.contains(r#""controller_total_wh":395000"#),
        "{}",
        ex.body
    );
}

#[test]
fn an_answer_taken_after_the_bound_is_no_answer() {
    let mut gu = FakeGu {
        link_up: true,
        ..FakeGu::default()
    };
    let read = GuRead::start(&mut gu, 1_000).expect("requested");
    gu.answers(Ok(400_000), 1_000 + BOUND_MS + 1);
    assert_eq!(
        read.poll(&mut gu, 1_000 + BOUND_MS + 2),
        GuPoll::Done(Err(EnergyReadError::Failed))
    );
    let read = GuRead::start(&mut gu, 10_000).expect("requested again");
    gu.answers(Ok(400_000), 10_000 + BOUND_MS);
    assert!(matches!(
        read.poll(&mut gu, 10_000 + BOUND_MS),
        GuPoll::Done(Ok(v)) if v.total_wh == 400_000
    ));
}

#[test]
fn the_energy_routes_need_an_installer_session() {
    let mut b = Bench::new(1, None, true);
    let valid = b.rig.authorization();
    let forged = b"Bearer 00000000000000000000000000000000".to_vec();
    for (method, path) in [("GET", ENERGY), ("POST", IMPORT), ("POST", RESET)] {
        // Refused before the body is read, whatever it holds.
        let req = crate::samples::request(method, path, "garbage");
        let call = crate::samples::route(&req).expect("routed");
        let Call::Installer(_, access) = call else {
            panic!("not an installer route")
        };
        let now = b.now();
        assert!(
            b.rig.auth.authorize(access, None, now).is_err(),
            "no token: {path}"
        );
        assert!(
            b.rig.auth.authorize(access, Some(&forged), now).is_err(),
            "a token that is no installer session: {path}"
        );
        assert!(
            b.rig.auth.authorize(access, Some(&valid), now).is_ok(),
            "an installer session passes: {path}"
        );
    }
}

// ---- 4.3b: import ------------------------------------------------------------------------

#[test]
fn scenario_import() {
    let mut b = Bench::new(1, None, true);
    b.reading(false, true);
    let confirmed = b
        .import_body(r#"{"controller_total_wh":400000}"#)
        .expect("parsed");
    let (_, wait) = b
        .drive_import(
            confirmed.controller_total_wh,
            Ok(400_000),
            Some((false, true, 0)),
        )
        .expect("staged");
    let stored = b.wait_stored(wait, Some((0, true)));
    let ex = b.finish(IMPORT, "imported", stored);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (200, r#"{"total_wh":400000}"#)
    );
    assert!(!b.rig.config.energy_meter().importable());
}

#[test]
fn a_three_phase_import_scales_the_total() {
    let mut b = Bench::new(3, None, true);
    b.reading(false, true);
    let (_, wait) = b
        .drive_import(400_000, Ok(400_000), Some((false, true, 0)))
        .expect("staged");
    b.wait_stored(wait, Some((0, true))).expect("stored");
    assert_eq!(b.total_wh(), 1_200_000);
}

#[test]
fn scenario_second_import() {
    let mut b = Bench::new(1, Some(record(400_000, 0, false, false)), true);
    b.reading(false, true);
    let err = b
        .drive_import(400_000, Ok(400_000), Some((false, true, 0)))
        .expect_err("refused");
    assert_eq!(err, ApiError::ImportNotAllowed);
    let ex = b.declared(IMPORT, "import_not_allowed", error_exchange(err));
    assert_eq!(ex.status, 409);
    assert_eq!(b.total_wh(), 400_000, "the meter is unchanged");
    b.rig.flash_all(true);
    assert_eq!(b.total_wh(), 400_000, "nothing was staged");
}

#[test]
fn scenario_import_during_an_unplug() {
    // One reading without a vehicle, the session not closed yet.
    let mut b = Bench::new(1, Some(record(0, 5_000, true, true)), true);
    b.reading(false, false);
    let err = b
        .drive_import(400_000, Ok(400_000), Some((false, false, 0)))
        .expect_err("refused");
    assert_eq!(err, ApiError::SessionChanging);
    b.declared(IMPORT, "session_changing", error_exchange(err));
    // Nothing was staged: whatever the writer stores (a periodic save) leaves the total alone.
    b.rig.flash_all(true);
    assert_eq!(b.total_wh(), 0);
    assert!(b.rig.config.energy_meter().importable());
}

#[test]
fn scenario_import_before_the_image_mark() {
    let mut b = Bench::new(1, None, false);
    b.reading(false, true);
    let err = b
        .drive_import(400_000, Ok(400_000), Some((false, true, 0)))
        .expect_err("refused");
    assert_eq!(err, ApiError::ImageNotConfirmed);
    b.declared(IMPORT, "image_not_confirmed", error_exchange(err));
    assert_eq!(b.total_wh(), 0);
}

#[test]
fn a_changed_controller_total_is_refused() {
    let mut b = Bench::new(1, None, true);
    b.reading(false, true);
    let err = b
        .drive_import(400_000, Ok(400_001), Some((false, true, 0)))
        .expect_err("refused");
    assert_eq!(err, ApiError::ControllerTotalChanged);
    b.declared(IMPORT, "controller_total_changed", error_exchange(err));
    assert_eq!(b.total_wh(), 0);
}

#[test]
fn the_link_down_or_a_failed_read_is_link_not_ready() {
    let mut b = Bench::new(1, None, true);
    b.gu.link_up = false;
    let now = b.now();
    let err = ImportFlow::start(&mut b.gu, now, 1).expect_err("refused");
    assert_eq!(err, ApiError::EnergyLinkNotReady);
    assert_eq!(err.status(), 503);
    b.declared(IMPORT, "link_not_ready", error_exchange(err));
    b.gu.link_up = true;
    let err = b
        .drive_import(400_000, Err(EnergyReadError::Failed), None)
        .expect_err("refused");
    assert_eq!(err, ApiError::EnergyLinkNotReady);
    assert_eq!(b.total_wh(), 0);
}

#[test]
fn no_answer_within_the_bound_is_link_not_ready() {
    let mut b = Bench::new(1, None, true);
    let now = b.now();
    let mut flow = ImportFlow::start(&mut b.gu, now, 400_000).expect("requested");
    let Bench { rig, gu, .. } = &mut b;
    rig.h.jump(BOUND_MS);
    let now = rig.now();
    assert_eq!(
        flow.poll(gu, &mut rig.config, rig.slots, now),
        ImportPoll::Pending,
        "the last instant of the bound"
    );
    rig.h.jump(1);
    let now = rig.now();
    assert_eq!(
        flow.poll(gu, &mut rig.config, rig.slots, now),
        ImportPoll::Refused(ApiError::EnergyLinkNotReady)
    );
}

#[test]
fn a_pending_read_makes_an_import_busy() {
    let mut b = Bench::new(1, None, true);
    let now = b.now();
    let _other = GuRead::start(&mut b.gu, now).expect("another read");
    let err = ImportFlow::start(&mut b.gu, now, 400_000).expect_err("busy");
    assert_eq!(err, ApiError::Busy);
    b.declared(IMPORT, "busy", error_exchange(err));
}

#[test]
fn a_second_job_while_one_is_pending_is_busy() {
    let mut b = Bench::new(1, None, true);
    b.reading(false, true);
    let (_, _wait) = b
        .drive_import(400_000, Ok(400_000), Some((false, true, 0)))
        .expect("staged");
    // The first job is staged and not stored: a reset and an import both answer busy.
    let slots = b.rig.slots;
    assert_eq!(stage_reset(&mut b.rig.config, slots), Err(ApiError::Busy));
    b.gu.pending = false;
    let err = b
        .drive_import(400_000, Ok(400_000), Some((false, true, 0)))
        .expect_err("busy");
    assert_eq!(err, ApiError::Busy);
    b.rig.flash_all(true);
    assert_eq!(b.total_wh(), 400_000, "the first job completed alone");
}

#[test]
fn a_failed_store_is_a_storage_error_and_changes_nothing() {
    let mut b = Bench::new(1, None, true);
    b.reading(false, true);
    let (_, wait) = b
        .drive_import(400_000, Ok(400_000), Some((false, true, 0)))
        .expect("staged");
    let stored = b.wait_stored(wait, Some((0, false)));
    assert_eq!(stored, Err(ApiError::StorageError));
    let ex = b.finish(IMPORT, "storage_error", stored);
    assert_eq!(ex.status, 503);
    assert_eq!(b.total_wh(), 0);
    assert!(b.rig.config.energy_meter().importable());
}

#[test]
fn a_save_past_the_bound_is_504_and_still_completes() {
    let mut b = Bench::new(1, None, true);
    b.reading(false, true);
    let (_, wait) = b
        .drive_import(400_000, Ok(400_000), Some((false, true, 0)))
        .expect("staged");
    // The flash writer is busy for longer than the bound.
    let late = b.wait_stored(wait, None);
    assert_eq!(late, Err(ApiError::SavePending));
    let ex = b.finish(IMPORT, "save_pending", late);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (504, r#"{"error":{"code":"save_pending"}}"#)
    );
    assert_eq!(b.total_wh(), 0, "not applied yet");
    // The client has gone; the job completes and the state shows the result.
    b.rig.flash_all(true);
    assert_eq!(b.total_wh(), 400_000);
    assert_eq!(
        api::state::EnergyView::of(b.rig.config.energy_meter()).total_wh,
        400_000
    );
}

#[test]
fn a_reading_after_the_answer_within_the_bound_stages_the_import() {
    let mut b = Bench::new(1, None, true);
    b.reading(false, true);
    // The reading comes 2 s after the answer: the import waits for it.
    let (_, wait) = b
        .drive_import(400_000, Ok(400_000), Some((false, true, 20)))
        .expect("staged");
    b.wait_stored(wait, Some((0, true))).expect("stored");
    assert_eq!(b.total_wh(), 400_000);
}

#[test]
fn no_reading_after_the_answer_by_the_bound_is_session_changing() {
    let mut b = Bench::new(1, None, true);
    b.reading(false, true);
    // Only the reading taken before the answer exists: it never passes the check.
    let err = b
        .drive_import(400_000, Ok(400_000), None)
        .expect_err("refused");
    assert_eq!(err, ApiError::SessionChanging);
    assert!(b.now() >= 65_000 + BOUND_MS);
    assert_eq!(b.total_wh(), 0);
}

proptest! {
    /// A status reading taken before the `$GU` answer never passes the import check: the import
    /// stages only when a reading was observed after the answer.
    #[test]
    fn invariant_a_reading_before_the_answer_never_passes(
        before in 0u8..4,
        after in prop::option::of(0u32..60),
        settled in any::<bool>(),
    ) {
        let mut b = Bench::new(1, None, true);
        for _ in 0..before {
            b.reading(false, true);
        }
        let reading = after.map(|t| (false, settled, t));
        let result = b.drive_import(400_000, Ok(400_000), reading);
        match result {
            Ok(_) => prop_assert!(after.is_some() && settled),
            Err(e) => {
                prop_assert_eq!(e, ApiError::SessionChanging);
                prop_assert!(after.is_none() || !settled || after.is_some_and(|t| t >= 50));
            }
        }
        prop_assert_eq!(b.total_wh(), 0, "nothing applies before the store");
    }
}

// ---- 4.3b: reset -------------------------------------------------------------------------

#[test]
fn scenario_unconfirmed_reset() {
    let mut b = Bench::new(1, Some(record(1_235_000, 0, false, false)), true);
    assert_eq!(b.reset_body("{}"), Err(ApiError::InvalidBody));
    let ex = error_exchange(ApiError::InvalidBody);
    assert_eq!(ex.status, 400);
    assert_declared("POST", RESET, &ex);
    assert_eq!(b.total_wh(), 1_235_000);
    b.rig.flash_all(true);
    assert_eq!(b.total_wh(), 1_235_000, "nothing was staged");
}

#[test]
fn scenario_confirmed_reset() {
    let mut b = Bench::new(1, Some(record(1_235_000, 0, false, false)), true);
    b.reset_body(r#"{"confirm":"energy-reset"}"#)
        .expect("confirmed");
    let slots = b.rig.slots;
    let ticket = stage_reset(&mut b.rig.config, slots).expect("staged");
    let wait = EnergyWait::new(ticket, b.now());
    let stored = b.wait_stored(wait, Some((0, true)));
    let ex = b.finish(RESET, "reset", stored);
    assert_eq!((ex.status, ex.body.as_str()), (200, r#"{"total_wh":0}"#));
    assert_eq!(
        api::state::EnergyView::of(b.rig.config.energy_meter()).total_wh,
        0,
        "the next state shows the zero"
    );
    assert!(b.rig.config.energy_meter().importable());
}

#[test]
fn the_reset_refusals_change_nothing() {
    let mut b = Bench::new(1, Some(record(1_235_000, 0, false, false)), false);
    let slots = b.rig.slots;
    // Before the image mark.
    let err = stage_reset(&mut b.rig.config, slots).expect_err("refused");
    assert_eq!(err, ApiError::ImageNotConfirmed);
    b.declared(RESET, "reset_image_not_confirmed", error_exchange(err));
    b.rig.config.image_confirmed();
    // A failed store.
    let ticket = stage_reset(&mut b.rig.config, slots).expect("staged");
    let wait = EnergyWait::new(ticket, b.now());
    // Busy while it is pending.
    assert_eq!(stage_reset(&mut b.rig.config, slots), Err(ApiError::Busy));
    b.declared(RESET, "reset_busy", error_exchange(ApiError::Busy));
    let stored = b.wait_stored(wait, Some((0, false)));
    assert_eq!(stored, Err(ApiError::StorageError));
    b.declared(
        RESET,
        "reset_storage_error",
        error_exchange(ApiError::StorageError),
    );
    assert_eq!(b.total_wh(), 1_235_000);
}

#[test]
fn a_reset_save_past_the_bound_is_504_and_still_completes() {
    let mut b = Bench::new(1, Some(record(1_235_000, 0, false, false)), true);
    let slots = b.rig.slots;
    let ticket = stage_reset(&mut b.rig.config, slots).expect("staged");
    let wait = EnergyWait::new(ticket, b.now());
    let late = b.wait_stored(wait, None);
    assert_eq!(late, Err(ApiError::SavePending));
    b.declared(
        RESET,
        "reset_save_pending",
        error_exchange(ApiError::SavePending),
    );
    b.rig.flash_all(true);
    assert_eq!(b.total_wh(), 0);
}

#[test]
fn a_handler_that_went_away_leaves_the_job_to_finish() {
    // Dropping the flow and the wait changes nothing: the staged job completes, its completion
    // is kept for the handler that is no longer there, and a later job is not confused by it.
    let mut b = Bench::new(1, Some(record(1_235_000, 0, false, false)), true);
    let slots = b.rig.slots;
    let gone = stage_reset(&mut b.rig.config, slots).expect("staged");
    b.rig.flash_all(true);
    assert_eq!(b.total_wh(), 0);
    let wait = EnergyWait::new(gone, 0);
    assert_eq!(wait.poll(&b.rig.energy, 1_000_000), WaitPoll::Done(Ok(0)));
}
