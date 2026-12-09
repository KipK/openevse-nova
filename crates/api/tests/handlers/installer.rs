//! Task 4.5: `installer/limits` through `api::installer::Applier` (design D3, "Installer
//! applier"), L1. [`Rig`] plays the firmware glue: the router and a real installer session, the
//! real `config` manager and its flash-writer loop over an in-memory flash, the submit task with
//! its channel to the charger loop, and the charger loop itself (a real `Charger` behind the
//! fake controller). "Stalled" means the test does not run the charger loop until it chooses to.
use std::collections::{BTreeMap, VecDeque};

use api::error::ApiError;
use api::installer::{
    apply_to_charger, render_limits, render_put_limits, Applier, PutPoll, Submission,
    APPLY_TIMEOUT_MS,
};
use api::installer_auth::{InstallerAuth, LoginStep};
use api::pin::PinHasher;
use api::route::{dispatch, Call, Request};
use api::state::{state_doc, Snapshot, StateContext};
use config::clock::ClockStatus;
use config::{
    decode_installer, decode_user, encode, validate_installer_max, Completion, ConfigManager,
    Credentials, InstallerTicket, Op, Record, RecordKey, Step, SystemConfig, RETRY_MS,
};
use proptest::prelude::*;

use crate::charger_support::{normal, ChargerHarness};
use crate::contract::assert_declared;
use crate::link_support::FakeController;
use crate::samples::{error_exchange, exchange, request, sample, Exchange, POLICY};

pub const PIN: &str = "482916";
pub const LIMITS: &str = "/api/v1/installer/limits";

fn record(r: &Record) -> Vec<u8> {
    encode(r).expect("a valid record").to_vec()
}

fn credentials() -> Vec<u8> {
    let installer_pin = PinHasher::new(PIN.as_bytes(), [7; 16], 1000)
        .expect("a valid PIN")
        .step(u32::MAX)
        .expect("one step hashes it all");
    record(&Record::Credentials(Credentials { installer_pin }))
}

/// The firmware around one applier. Every response it renders goes through `assert_declared`.
pub struct Rig {
    pub h: ChargerHarness,
    pub config: ConfigManager,
    pub applier: Applier,
    pub auth: InstallerAuth,
    /// Flash contents by record key.
    pub flash: BTreeMap<u8, Vec<u8>>,
    /// The channel from the submit task to the charger loop.
    pub channel: VecDeque<Submission>,
    /// Every installer maximum the charger loop applied, in order.
    pub applied: Vec<u32>,
    /// Commissioning applies: (max carried, permanent limit right after).
    pub commissionings: Vec<(u32, u32)>,
    /// Ticketed installer verdicts delivered, in order.
    pub verdicts: Vec<Completion>,
    /// Outcomes of system writes, in order.
    pub system_results: Vec<Result<(), ApiError>>,
    /// The staged PUT whose verdict has not come yet, with its value.
    pub writing: Option<(InstallerTicket, u32)>,
    session: Option<Vec<u8>>,
}

impl Rig {
    /// A claimed unit (PIN [`PIN`]); with `installer_ma`, commissioned at that maximum with the
    /// user limit at it; with `system`, that system record. Not started: see [`Rig::new`].
    pub fn bare(installer_ma: Option<u32>, system: Option<&SystemConfig>) -> Rig {
        let mut flash = BTreeMap::new();
        flash.insert(RecordKey::Credentials as u8, credentials());
        if let Some(max) = installer_ma {
            let installer = validate_installer_max(max).expect("a valid maximum");
            flash.insert(
                RecordKey::Installer as u8,
                record(&Record::Installer(installer)),
            );
            flash.insert(RecordKey::User as u8, record(&Record::User(normal(max))));
        }
        if let Some(system) = system {
            flash.insert(
                RecordKey::System as u8,
                record(&Record::System(system.clone())),
            );
        }
        let entries: Vec<(RecordKey, &[u8])> = flash
            .iter()
            .map(|(k, v)| (RecordKey::from_u8(*k).expect("a key"), v.as_slice()))
            .collect();
        let config = ConfigManager::load(&entries, [0xa1, 0xb2, 0xc3]);
        let mut ctl = FakeController::charging_v9();
        ctl.at_events = true;
        let h = ChargerHarness::new(config.charger_config(), config.boot_settings(), ctl);
        Rig {
            h,
            applier: Applier::new(config.accepted_installer_max_ma()),
            auth: InstallerAuth::from_config(&config),
            config,
            flash,
            channel: VecDeque::new(),
            applied: Vec::new(),
            commissionings: Vec::new(),
            verdicts: Vec::new(),
            system_results: Vec::new(),
            writing: None,
            session: None,
        }
    }

    /// [`Rig::bare`], synced and settled past Nova's start window (charging when commissioned).
    pub fn new(installer_ma: Option<u32>, system: Option<&SystemConfig>) -> Rig {
        let mut rig = Rig::bare(installer_ma, system);
        rig.h.start();
        rig.h.advance(65_000);
        rig
    }

    pub fn now(&self) -> u64 {
        self.h.now
    }

    /// The `Authorization` header of a live installer session, logging in once.
    pub fn authorization(&mut self) -> Vec<u8> {
        if let Some(header) = &self.session {
            return header.clone();
        }
        let body = format!(r#"{{"pin":"{PIN}"}}"#);
        let req = request("POST", "/api/v1/auth/login", &body);
        let Ok(Call::Login(gated)) = dispatch(&POLICY, &req) else {
            panic!("not the login route")
        };
        let now = self.now();
        let mut login = self.auth.begin_login(gated, now).expect("admitted");
        let token = loop {
            match self.auth.step_login(login, u32::MAX, now, || [9; 16]) {
                Ok(LoginStep::Pending(next)) => login = next,
                Ok(LoginStep::Session(token)) => break token,
                Err(e) => panic!("login refused: {e:?}"),
            }
        };
        let header = format!("Bearer {}", token.as_str()).into_bytes();
        self.session = Some(header.clone());
        header
    }

    /// Router, session and gate as the glue runs them; the action gets the opened call.
    pub fn installer_call<T>(
        &mut self,
        method: &str,
        path: &str,
        body: &str,
        act: impl FnOnce(&mut Rig, Call<'_>, &api::auth::Authorized) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let header = self.authorization();
        let req = Request {
            authorization: Some(&header),
            ..request(method, path, body)
        };
        let call = dispatch(&POLICY, &req)?;
        let authorized = self.auth.authorize(req.authorization, self.now())?;
        act(self, call, &authorized)
    }

    /// `PUT installer/limits` up to its staging; a refusal is rendered and checked.
    pub fn put_limits(&mut self, body: &str) -> Result<InstallerTicket, Exchange> {
        let staged = self.installer_call("PUT", LIMITS, body, |rig, call, authorized| {
            let Call::PutInstallerLimits(gated) = call else {
                panic!("not the limits PUT")
            };
            let installer = gated.open(authorized)?;
            rig.stage(installer.max_current_ma())
        });
        staged.map_err(|e| {
            let ex = error_exchange(e);
            assert_declared("PUT", LIMITS, &ex);
            ex
        })
    }

    /// Stages a validated value as the flash-writer task does for a PUT.
    pub fn stage(&mut self, max_ma: u32) -> Result<InstallerTicket, ApiError> {
        let installer = validate_installer_max(max_ma).expect("validated by the router");
        let now = self.now();
        let ticket = self.applier.stage(&mut self.config, now, installer)?;
        self.writing = Some((ticket, max_ma));
        Ok(ticket)
    }

    /// The handler's poll; a finished PUT is rendered and checked against the contract.
    pub fn poll(&mut self, ticket: InstallerTicket) -> Option<Exchange> {
        match self.applier.poll_put(ticket, self.now()) {
            PutPoll::Pending => None,
            PutPoll::Done(result) => {
                let ex = exchange(|b| render_put_limits(result, b));
                assert_declared("PUT", LIMITS, &ex);
                Some(ex)
            }
        }
    }

    /// Hands a completion to the applier. For a PUT's verdict, checks that a decrease (below
    /// the value accepted now) is never lost to a failed write, and that a refusal changes
    /// nothing.
    fn deliver(&mut self, completion: Completion) {
        let now = self.now();
        let before = self.applier.accepted_max_ma();
        self.applier.completed(now, &completion);
        let ticket = match completion {
            Completion::InstallerStored { ticket, .. }
            | Completion::InstallerUnsaved { ticket, .. } => ticket,
            Completion::InstallerRefused { ticket, .. } => Some(ticket),
            other => {
                if let Some(r) = api::installer::system_result(&other) {
                    self.system_results.push(r);
                }
                None
            }
        };
        if let Some(ticket) = ticket {
            let (staged, max_ma) = self.writing.take().expect("a staged PUT");
            assert_eq!(ticket, staged, "one verdict per staged PUT");
            let after = self.applier.accepted_max_ma();
            if max_ma < before {
                assert_eq!(after, max_ma, "a decrease was lost: {completion:?}");
            }
            if matches!(completion, Completion::InstallerRefused { .. }) {
                assert_eq!(after, before, "a refused write changed the accepted value");
            }
            self.verdicts.push(completion);
        }
    }

    /// One turn of the flash writer; the operation succeeds or fails on flash. False when
    /// nothing was due.
    pub fn flash(&mut self, ok: bool) -> bool {
        let now = self.now();
        match self.config.poll_write(now) {
            Some(Step::Run(op)) => {
                if ok {
                    match &op {
                        Op::Write { key, bytes } => {
                            self.flash.insert(*key as u8, bytes.to_vec());
                        }
                        Op::Erase { key } => {
                            self.flash.remove(&(*key as u8));
                        }
                    }
                }
                if let Some(c) = self.config.done(now, op.key(), ok) {
                    self.deliver(c);
                }
                true
            }
            Some(Step::Report(c)) => {
                self.deliver(c);
                true
            }
            None => false,
        }
    }

    /// Runs the flash writer until nothing is due now.
    pub fn flash_all(&mut self, ok: bool) {
        for _ in 0..10 {
            if !self.flash(ok) {
                return;
            }
        }
        panic!("the flash writer never settled");
    }

    /// The submit task: what `poll_submit` hands out goes into the channel, at most one
    /// submission in flight.
    pub fn submit(&mut self) {
        if let Some(s) = self.applier.poll_submit() {
            self.channel.push_back(s);
        }
        assert!(
            self.channel.len() <= 1 && self.applier.poll_submit().is_none(),
            "more than one submission in flight"
        );
    }

    /// The charger loop takes one message. `None` when the channel is empty. Checks that only
    /// the latest accepted value is applied, that no value runs above the stored one (so an
    /// increase runs only once stored), and records what a commissioning sets.
    pub fn core_run(&mut self) -> Option<bool> {
        let s = self.channel.pop_front()?;
        let latest = self.applier.accepted_max_ma();
        let stored = self.stored_installer();
        let Rig {
            applier,
            h,
            applied,
            commissionings,
            ..
        } = self;
        Some(applier.run(&s, |s| {
            assert_eq!(s.max_ma(), latest, "a superseded value reached the charger");
            // An increase never runs before it is stored: nothing runs above the flash.
            assert!(
                stored.is_some_and(|m| s.max_ma() <= m),
                "{} mA runs above the stored {stored:?}",
                s.max_ma()
            );
            apply_to_charger(&mut h.ch, h.now, s);
            h.installer_max_ma = s.max_ma();
            if s.commissioning() {
                h.user_permanent_ma = s.max_ma();
                commissionings.push((s.max_ma(), h.ch.settings().permanent_ma));
            }
            applied.push(s.max_ma());
        }))
    }

    /// Submit and run until nothing is pending (the charger loop is not stalled).
    pub fn apply_all(&mut self) {
        for _ in 0..10 {
            self.submit();
            if self.core_run().is_none() {
                return;
            }
        }
        panic!("the submit path never settled");
    }

    pub fn running_ma(&self) -> u32 {
        self.h.ch.config().installer_max_ma
    }

    pub fn stored_installer(&self) -> Option<u32> {
        let bytes = self.flash.get(&(RecordKey::Installer as u8))?;
        Some(decode_installer(bytes).ok()?.max_current_ma())
    }

    pub fn stored_user_permanent_ma(&self) -> Option<u32> {
        let bytes = self.flash.get(&(RecordKey::User as u8))?;
        Some(decode_user(bytes).ok()?.permanent_ma)
    }

    /// A whole PUT with a working core: stage, write, apply, answer.
    pub fn put_through(&mut self, body: &str, flash_ok: bool) -> Exchange {
        let ticket = match self.put_limits(body) {
            Ok(t) => t,
            Err(refused) => return refused,
        };
        self.flash_all(flash_ok);
        self.apply_all();
        self.poll(ticket).expect("the PUT is done")
    }

    /// A PUT whose verdict comes while the charger loop is stalled: 504 after the timeout.
    pub fn put_stalled(&mut self, body: &str, flash_ok: bool) -> Exchange {
        let ticket = self.put_limits(body).expect("staged");
        self.flash_all(flash_ok);
        self.submit();
        assert_eq!(self.poll(ticket), None, "waiting for the charger");
        self.h.jump(APPLY_TIMEOUT_MS + 1);
        self.poll(ticket).expect("timed out")
    }

    pub fn get_limits(&mut self) -> Exchange {
        let view = self
            .installer_call("GET", LIMITS, "", |rig, call, authorized| {
                let Call::GetInstallerLimits(gated) = call else {
                    panic!("not the limits GET")
                };
                gated.open(authorized)?;
                Ok(rig.applier.view(&rig.config))
            })
            .expect("authorized");
        let ex = exchange(|b| render_limits(view, b));
        assert_declared("GET", LIMITS, &ex);
        ex
    }
}

fn limits_body(max: u32, saved: bool) -> String {
    format!(r#"{{"max_current_ma":{max},"saved":{saved},"apply_pending":false}}"#)
}

fn put(max: u32) -> String {
    format!(r#"{{"max_current_ma":{max}}}"#)
}

const STORAGE_ERROR: &str = r#"{"error":{"code":"storage_error"}}"#;
const APPLY_PENDING: &str = r#"{"error":{"code":"stored_apply_pending"}}"#;

#[test]
fn scenario_installer_lowers_the_maximum_through_the_api() {
    let mut rig = Rig::new(Some(32_000), None);
    assert_eq!(rig.h.ctl.capacity_a, 32, "charging at 32000 mA");
    let from = rig.h.sent.len();
    let ex = rig.put_through(&put(16_000), true);
    sample("InstallerLimits", "lowered", &ex);
    assert_eq!((ex.status, ex.body), (200, limits_body(16_000, true)));
    assert_eq!(rig.running_ma(), 16_000);
    assert_eq!(rig.stored_installer(), Some(16_000));
    rig.h.advance(2000);
    assert_eq!(rig.h.control_frames_from(from).first(), Some(&"SC 16 V"));
    assert_eq!(rig.h.ctl.capacity_a, 16);
    assert_eq!(rig.get_limits().body, limits_body(16_000, true));
}

#[test]
fn scenario_two_puts_with_a_stalled_core() {
    let mut rig = Rig::new(Some(20_000), None);
    let first = rig.put_stalled(&put(32_000), true);
    sample("InstallerLimits", "stalled_core", &first);
    assert_eq!((first.status, first.body.as_str()), (504, APPLY_PENDING));
    let get = rig.get_limits();
    assert_eq!(
        get.body,
        r#"{"max_current_ma":32000,"saved":true,"apply_pending":true}"#
    );
    sample("InstallerLimits", "apply_pending", &get);
    // The second PUT is stored before the loop resumes.
    let second = rig.put_limits(&put(16_000)).expect("staged");
    rig.flash_all(true);
    rig.apply_all();
    let ex = rig.poll(second).expect("applied");
    assert_eq!((ex.status, ex.body), (200, limits_body(16_000, true)));
    assert_eq!(rig.applied, [16_000], "32000 mA never reached the charger");
    assert_eq!(rig.running_ma(), 16_000);
    assert_eq!(rig.stored_installer(), Some(16_000));
    rig.h.advance(5000);
    assert!(rig.h.ctl.capacity_a <= 16);
}

#[test]
fn scenario_commissioning_sets_the_running_limit() {
    let mut rig = Rig::new(None, None);
    assert_eq!(rig.get_limits().body, limits_body_null());
    let ex = rig.put_through(&put(32_000), true);
    sample("InstallerLimits", "commissioned", &ex);
    assert_eq!((ex.status, ex.body), (200, limits_body(32_000, true)));
    assert_eq!(rig.commissionings, [(32_000, 32_000)]);
    assert_eq!(rig.h.ch.settings().permanent_ma, 32_000, "not 6000 mA");
    assert_eq!(rig.running_ma(), 32_000);
    assert_eq!(rig.stored_user_permanent_ma(), Some(32_000));
    assert_eq!(rig.stored_installer(), Some(32_000));
}

fn limits_body_null() -> String {
    r#"{"max_current_ma":null,"saved":true,"apply_pending":false}"#.to_owned()
}

#[test]
fn scenario_invalid_installer_value() {
    let mut rig = Rig::new(Some(32_000), None);
    let ex = rig.put_limits(&put(100_000)).expect_err("refused");
    sample("InstallerLimits", "invalid_value", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (
            422,
            r#"{"error":{"code":"invalid_field","field":"max_current_ma","min":6000,"max":80000}}"#
        )
    );
    assert!(!rig.flash(true), "nothing stored");
    rig.apply_all();
    assert!(rig.applied.is_empty(), "nothing applied");
    assert_eq!(rig.running_ma(), 32_000);
}

#[test]
fn scenario_storage_failure_on_an_increase() {
    let mut rig = Rig::new(Some(16_000), None);
    let ex = rig.put_through(&put(32_000), false);
    sample("InstallerLimits", "increase_not_stored", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (503, STORAGE_ERROR));
    assert_eq!(rig.running_ma(), 16_000);
    assert!(rig.applied.is_empty());
    assert_eq!(rig.stored_installer(), Some(16_000));
}

fn warnings_of(rig: &Rig) -> String {
    let ctx = StateContext {
        clock: ClockStatus::Synced { last_sync_age_s: 5 },
        clock_jumped: false,
        pin_status: rig.config.pin_status(),
        commissioned: rig.config.is_commissioned(),
        warnings: rig.config.warnings(),
    };
    let snapshot = Snapshot::read(&rig.h.ch, rig.now());
    let ex = exchange(|b| api::render::json(200, &state_doc(&snapshot, rig.now(), &ctx), b));
    assert_declared("GET", "/api/v1/state", &ex);
    let (_, warnings) = ex.body.split_once(r#""warnings":"#).expect("warnings");
    warnings.to_owned()
}

#[test]
fn scenario_storage_failure_on_a_decrease() {
    let mut rig = Rig::new(Some(32_000), None);
    let from = rig.h.sent.len();
    let ex = rig.put_through(&put(16_000), false);
    sample("InstallerLimits", "unsaved_decrease", &ex);
    assert_eq!((ex.status, ex.body), (200, limits_body(16_000, false)));
    assert_eq!(rig.running_ma(), 16_000);
    assert_eq!(rig.stored_installer(), Some(32_000));
    assert!(warnings_of(&rig).contains("installer_config_not_saved"));
    assert_eq!(rig.get_limits().body, limits_body(16_000, false));
    rig.h.advance(2000);
    assert_eq!(rig.h.control_frames_from(from).first(), Some(&"SC 16 V"));
    // The retry stores it; the warning clears.
    rig.h.jump(RETRY_MS);
    rig.flash_all(true);
    assert_eq!(rig.stored_installer(), Some(16_000));
    assert!(!warnings_of(&rig).contains("installer_config_not_saved"));
    assert_eq!(rig.get_limits().body, limits_body(16_000, true));
}

/// 32000 mA stored, 16000 mA running unsaved (its retry queued).
fn unsaved_16000() -> Rig {
    let mut rig = Rig::new(Some(32_000), None);
    let ex = rig.put_through(&put(16_000), false);
    assert_eq!(ex.body, limits_body(16_000, false));
    rig
}

#[test]
fn scenario_failed_write_above_an_unsaved_decrease() {
    // Review case C: 24000 is an increase against the 16000 running, not a decrease against
    // the 32000 stored.
    let mut rig = unsaved_16000();
    let ex = rig.put_through(&put(24_000), false);
    assert_eq!((ex.status, ex.body.as_str()), (503, STORAGE_ERROR));
    assert_eq!(rig.running_ma(), 16_000);
    assert_eq!(rig.applier.accepted_max_ma(), 16_000);
    assert_eq!(rig.applied, [16_000]);
    // The retry still stores the accepted 16000, never 24000.
    rig.h.jump(RETRY_MS);
    rig.flash_all(true);
    assert_eq!(rig.stored_installer(), Some(16_000));
}

#[test]
fn scenario_unsaved_decrease_while_an_older_value_is_in_flight() {
    // Review case B.
    let mut rig = Rig::new(Some(20_000), None);
    let first = rig.put_stalled(&put(32_000), true);
    assert_eq!(first.body, APPLY_PENDING);
    let second = rig.put_limits(&put(16_000)).expect("staged");
    rig.flash_all(false);
    rig.submit();
    assert_eq!(
        rig.channel.len(),
        1,
        "nothing overtakes the value in flight"
    );
    assert_eq!(rig.poll(second), None);
    // The loop resumes: the 32000 in flight is dropped, then 16000 runs.
    rig.apply_all();
    let ex = rig.poll(second).expect("applied");
    assert_eq!((ex.status, ex.body), (200, limits_body(16_000, false)));
    assert_eq!(rig.applied, [16_000], "32000 mA never ran");
    assert_eq!(rig.running_ma(), 16_000);
    assert_eq!(rig.stored_installer(), Some(32_000));
}

#[test]
fn review_case_a_retry_superseded_while_queued() {
    let mut rig = unsaved_16000();
    // PUT 20000 replaces the queued retry of 16000.
    let ex = rig.put_through(&put(20_000), true);
    assert_eq!(ex.body, limits_body(20_000, true));
    rig.h.jump(RETRY_MS);
    rig.flash_all(true);
    assert_eq!(rig.stored_installer(), Some(20_000));
    assert_eq!(rig.running_ma(), 20_000);
}

#[test]
fn review_case_a_retry_in_flight_when_the_put_is_staged() {
    for retry_ok in [true, false] {
        let mut rig = unsaved_16000();
        rig.h.jump(RETRY_MS);
        let Some(Step::Run(retry)) = rig.config.poll_write(rig.now()) else {
            panic!("the retry starts")
        };
        let ticket = rig.put_limits(&put(20_000)).expect("staged");
        // The retry's completion arrives first and carries no ticket: it is not the PUT's.
        if retry_ok {
            rig.flash
                .insert(RecordKey::Installer as u8, retry_write_bytes(&retry));
        }
        let c = rig
            .config
            .done(rig.now(), retry.key(), retry_ok)
            .expect("a completion");
        assert!(matches!(
            c,
            Completion::InstallerStored { ticket: None, .. }
                | Completion::InstallerUnsaved { ticket: None, .. }
        ));
        rig.applier.completed(rig.now(), &c);
        assert_eq!(rig.poll(ticket), None, "a retry is never the PUT's verdict");
        rig.flash_all(true);
        rig.apply_all();
        let ex = rig.poll(ticket).expect("done");
        assert_eq!(ex.body, limits_body(20_000, true));
        assert_eq!(rig.stored_installer(), Some(20_000));
        assert_eq!(rig.running_ma(), 20_000);
    }
}

fn retry_write_bytes(op: &Op) -> Vec<u8> {
    match op {
        Op::Write { bytes, .. } => bytes.to_vec(),
        Op::Erase { .. } => panic!("a write"),
    }
}

#[test]
fn superseded_commissioning_put_still_sets_the_user_limit() {
    let mut rig = Rig::new(None, None);
    let first = rig.put_stalled(&put(32_000), true);
    assert_eq!(first.body, APPLY_PENDING);
    let second = rig.put_limits(&put(24_000)).expect("staged");
    rig.flash_all(true);
    rig.apply_all();
    let ex = rig.poll(second).expect("applied");
    assert_eq!(ex.body, limits_body(24_000, true));
    assert_eq!(rig.applied, [24_000], "the superseded 32000 never ran");
    assert_eq!(rig.commissionings, [(24_000, 24_000)]);
    assert_eq!(rig.h.ch.settings().permanent_ma, 24_000);
    // The flag is cleared by that apply: a later PUT is not a commissioning.
    let ex = rig.put_through(&put(16_000), true);
    assert_eq!(ex.status, 200);
    assert_eq!(rig.commissionings.len(), 1);
}

#[test]
fn a_put_while_the_previous_write_has_no_verdict_is_busy() {
    let mut rig = Rig::new(Some(32_000), None);
    // The first handler went away after staging; its write still runs.
    let _abandoned = rig.put_limits(&put(16_000)).expect("staged");
    let ex = rig.put_limits(&put(20_000)).expect_err("busy");
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"busy"}}"#)
    );
    sample("InstallerLimits", "busy", &ex);
    // The abandoned PUT's verdict is still adopted and applied.
    rig.flash_all(true);
    rig.apply_all();
    assert_eq!(rig.running_ma(), 16_000);
    let ex = rig.put_through(&put(20_000), true);
    assert_eq!(ex.body, limits_body(20_000, true));
}

#[test]
fn a_put_during_a_factory_reset_is_busy() {
    let mut rig = Rig::new(Some(32_000), None);
    rig.config.factory_reset(rig.now());
    let ex = rig.put_limits(&put(16_000)).expect_err("busy");
    assert_eq!(ex.status, 503);
    assert_eq!(rig.running_ma(), 32_000);
}

// ---- proptest: two sessions, write failures, retries, stalls, replies ----

#[derive(Debug, Clone)]
enum Action {
    Put { session: usize, max_ma: u32 },
    Poll { session: usize },
    Cancel { session: usize },
    Flash { ok: bool },
    Advance { ms: u64 },
    Submit,
    CoreRun,
}

fn action() -> impl Strategy<Value = Action> {
    let max = prop::sample::select(vec![
        6_000u32, 8_000, 16_000, 20_000, 24_000, 32_000, 40_000,
    ]);
    prop_oneof![
        3 => (0..2usize, max).prop_map(|(session, max_ma)| Action::Put { session, max_ma }),
        2 => (0..2usize).prop_map(|session| Action::Poll { session }),
        1 => (0..2usize).prop_map(|session| Action::Cancel { session }),
        4 => any::<bool>().prop_map(|ok| Action::Flash { ok }),
        2 => prop::sample::select(vec![10u64, 500, RETRY_MS, APPLY_TIMEOUT_MS + 1])
            .prop_map(|ms| Action::Advance { ms }),
        2 => Just(Action::Submit),
        2 => Just(Action::CoreRun),
    ]
}

/// Once the charger loop has drained: running = latest accepted ≤ stored (equal when saved).
fn check_converged(rig: &Rig) -> Result<(), TestCaseError> {
    let accepted = rig.applier.accepted_max_ma();
    prop_assert_eq!(rig.running_ma(), accepted);
    prop_assert_eq!(accepted, rig.config.accepted_installer_max_ma());
    prop_assert!(!rig.applier.apply_pending());
    match rig.stored_installer() {
        Some(stored) => {
            prop_assert!(
                accepted <= stored,
                "accepted {} > stored {}",
                accepted,
                stored
            );
            if !rig.config.warnings().installer_not_saved {
                prop_assert_eq!(accepted, stored);
            }
        }
        None => prop_assert_eq!(accepted, 0, "a value runs that was never stored"),
    }
    // After a commissioning the running permanent limit equals the maximum it carried.
    for (max, permanent) in &rig.commissionings {
        prop_assert_eq!(max, permanent);
    }
    let commissioned = rig.verdicts.iter().any(|c| {
        matches!(
            c,
            Completion::InstallerStored {
                commissioning: true,
                ..
            }
        )
    });
    prop_assert_eq!(commissioned, !rig.commissionings.is_empty());
    Ok(())
}

fn run_actions(initial: Option<u32>, actions: &[Action]) -> Result<(), TestCaseError> {
    let mut rig = Rig::bare(initial, None);
    let mut handlers: [Option<(InstallerTicket, u32)>; 2] = [None, None];
    for a in actions {
        match *a {
            Action::Put { session, max_ma } => {
                if handlers[session].is_some() {
                    continue;
                }
                let writing = rig.writing.is_some();
                match rig.stage(max_ma) {
                    Ok(ticket) => {
                        prop_assert!(!writing);
                        handlers[session] = Some((ticket, max_ma));
                    }
                    Err(e) => {
                        prop_assert!(writing && e == ApiError::Busy, "{:?}", e);
                        let ex = error_exchange(e);
                        assert_declared("PUT", LIMITS, &ex);
                    }
                }
            }
            Action::Poll { session } => {
                let Some((ticket, max_ma)) = handlers[session] else {
                    continue;
                };
                let PutPoll::Done(result) = rig.applier.poll_put(ticket, rig.now()) else {
                    continue;
                };
                handlers[session] = None;
                let ex = exchange(|b| render_put_limits(result, b));
                assert_declared("PUT", LIMITS, &ex);
                if let Ok(view) = result {
                    prop_assert_eq!(view.max_current_ma, Some(max_ma));
                    prop_assert_eq!(rig.running_ma(), max_ma, "a 200 means it runs");
                }
            }
            Action::Cancel { session } => handlers[session] = None,
            Action::Flash { ok } => {
                rig.flash(ok);
            }
            Action::Advance { ms } => rig.h.jump(ms),
            Action::Submit => rig.submit(),
            Action::CoreRun => {
                rig.core_run();
            }
        }
    }
    // Replies drain: the charger loop runs whatever is pending, nothing else changes.
    rig.apply_all();
    check_converged(&rig)?;
    // The flash recovers: retries and queued writes end, and everything converges on stored.
    for _ in 0..10 {
        rig.flash_all(true);
        match rig.config.next_deadline_ms() {
            Some(t) if t > rig.now() => rig.h.jump(t - rig.now()),
            _ => break,
        }
    }
    rig.apply_all();
    check_converged(&rig)?;
    prop_assert!(!rig.config.warnings().installer_not_saved);
    prop_assert_eq!(rig.stored_installer().unwrap_or(0), rig.running_ma());
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn installer_puts_converge_on_the_latest_accepted_value(
        initial in prop_oneof![Just(None), (6..=40u32).prop_map(|a| Some(a * 1000))],
        actions in prop::collection::vec(action(), 1..60),
    ) {
        run_actions(initial, &actions)?;
    }
}

/// The review cases as action scripts, so the proptest's oracle is shown to cover them.
#[test]
fn review_cases_through_the_proptest_oracle() {
    use Action::*;
    let put = |session, max_ma| Put { session, max_ma };
    let cases: [(Option<u32>, Vec<Action>); 4] = [
        // A: PUT 16000 fails (unsaved decrease), PUT 20000 stored while the retry is due.
        (
            Some(32_000),
            vec![
                put(0, 16_000),
                Flash { ok: false },
                Advance { ms: RETRY_MS },
                put(1, 20_000),
                Flash { ok: true },
                Flash { ok: true },
            ],
        ),
        // B: 32000 in flight on a stalled loop, 16000 fails (unsaved decrease).
        (
            Some(20_000),
            vec![
                put(0, 32_000),
                Flash { ok: true },
                Submit,
                Advance {
                    ms: APPLY_TIMEOUT_MS + 1,
                },
                Poll { session: 0 },
                put(1, 16_000),
                Flash { ok: false },
                Submit,
                CoreRun,
                Submit,
                CoreRun,
                Poll { session: 1 },
            ],
        ),
        // C: 16000 unsaved, PUT 24000 fails.
        (
            Some(32_000),
            vec![
                put(0, 16_000),
                Flash { ok: false },
                Submit,
                CoreRun,
                Poll { session: 0 },
                put(1, 24_000),
                Flash { ok: false },
                Poll { session: 1 },
            ],
        ),
        // A 504'd commissioning PUT superseded before the loop applies it.
        (
            None,
            vec![
                put(0, 32_000),
                Flash { ok: true },
                Flash { ok: true },
                Submit,
                Advance {
                    ms: APPLY_TIMEOUT_MS + 1,
                },
                Poll { session: 0 },
                put(1, 24_000),
                Flash { ok: true },
                CoreRun,
            ],
        ),
    ];
    for (initial, actions) in cases {
        run_actions(initial, &actions).unwrap_or_else(|e| panic!("{actions:?}: {e}"));
    }
}
