//! Task 4.5: `installer/limits` through `api::installer::Applier` (design D3, "Installer
//! applier"), L1. [`Rig`] plays the firmware glue: the router and a real installer session, the
//! real `config` manager and its flash-writer loop over an in-memory flash, the submit task with
//! its channel to the charger loop, and the charger loop itself (a real `Charger` behind the
//! fake controller). "Stalled" means the test does not run the charger loop until it chooses to;
//! a "lost" doorbell is removed from the channel unread.
use std::collections::{BTreeMap, VecDeque};

use api::auth::Access;
use api::error::ApiError;
use api::installer::{
    apply_to_charger, render_limits, render_put_limits, Applier, Doorbell, LimitsView, PutPoll,
    APPLY_TIMEOUT_MS, KEPT_PUTS, RESUBMIT_MS,
};
use api::installer_auth::{InstallerAuth, LoginStep};
use api::pin::PinHasher;
use api::queue::Slots;
use api::route::{dispatch, Call, InstallerCall, Request};
use api::state::{
    info_doc, state_doc, FlashErases, NetworkView, SettingsView, Snapshot, StateContext,
};
use config::clock::ClockStatus;
use config::{
    decode_credentials, decode_installer, decode_user, encode, validate_installer, CertificateOp,
    Completion, ConfigManager, Credentials, InstallerTicket, Op, OpResult, Pages, Record,
    RecordKey, Step, SystemConfig, RETRY_MS,
};
use evse_core::charger::{Command, Mode};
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
    record(&Record::Credentials(Credentials {
        installer_pin,
        open_pages: Pages::DEFAULT,
    }))
}

/// m3-settings-by-subject 2.5: what `info` says of the pages and the phases, by the state of the unit.
#[test]
fn info_shows_the_pages_open_now_and_the_chosen_phases() {
    let shown = |rig: &Rig, case: &str| {
        let settings = SettingsView {
            hostname: rig.config.system().hostname.as_str(),
            open_pages: rig.auth.open_pages(),
            phases: rig.config.chosen_phases(),
        };
        let network = NetworkView::default();
        let doc = info_doc(
            "0.1.0",
            "build",
            [1; 6],
            settings,
            FlashErases::default(),
            None,
            network,
        );
        let ex = exchange(|b| api::render::json(200, &doc, b));
        assert_declared("GET", "/api/v1/info", &ex);
        sample("Info", case, &ex);
        let at = ex.body.find(r#""open_pages""#).expect("the field");
        ex.body[at..].to_string()
    };
    let claimed = Rig::bare(Some(32_000), None);
    assert_eq!(
        shown(&claimed, "pages_default"),
        r#""open_pages":["schedule"],"phases":1}"#
    );
    assert_eq!(
        shown(&claimed.with_every_page_open(), "pages_all"),
        r#""open_pages":["schedule","solar","shedding","vehicle","network","mqtt","measurements","energy","firmware","display"],"phases":1}"#
    );
    let fresh = Rig::boot(BTreeMap::new());
    assert_eq!(
        shown(&fresh, "pages_no_password"),
        r#""open_pages":["schedule"],"phases":null}"#
    );
    let mut flash = claimed.flash.clone();
    flash.remove(&(RecordKey::Credentials as u8));
    assert_eq!(
        shown(&Rig::boot(flash), "pages_lost"),
        r#""open_pages":[],"phases":1}"#
    );
}

/// The firmware around one applier. Every response it renders goes through `assert_declared`.
pub struct Rig {
    pub h: ChargerHarness,
    pub config: ConfigManager,
    pub applier: Applier,
    pub auth: InstallerAuth,
    /// The command path and its factory-reset latch (a static in the firmware).
    pub slots: &'static Slots,
    /// Flash contents by record key.
    pub flash: BTreeMap<u8, Vec<u8>>,
    /// The channel from the submit task to the charger loop.
    pub channel: VecDeque<Doorbell>,
    /// The flash operation in flight, between `flash_start` and `flash_end`.
    pub in_flash: Option<Op>,
    /// The same for an operation on the broker certificate.
    pub in_certificate: Option<CertificateOp>,
    /// Every installer maximum the charger loop applied, in order.
    pub applied: Vec<u32>,
    /// Commissioning applies: (max carried, permanent limit right after).
    pub commissionings: Vec<(u32, u32)>,
    /// Ticketed installer verdicts delivered, in order.
    pub verdicts: Vec<Completion>,
    /// Outcomes of system writes, in order.
    pub system_results: Vec<Result<(), ApiError>>,
    /// Outcomes of MQTT writes, in order.
    pub mqtt_results: Vec<Result<(), ApiError>>,
    /// Every completion delivered, as the appliers see them.
    pub completions: Vec<Completion>,
    /// Outcomes of shedding writes, in order.
    pub shedding_results: Vec<Result<(), ApiError>>,
    /// Outcomes of solar writes, in order.
    pub solar_results: Vec<Result<(), ApiError>>,
    /// Outcomes of AP password writes, in order.
    pub ap_password_results: Vec<Result<(), ApiError>>,
    /// Outcomes of the changes of the input token, in order.
    pub token_results: Vec<Result<(), ApiError>>,
    /// Completions of the meter jobs, for the energy handlers.
    pub energy: api::energy::EnergyResults,
    /// The staged PUT whose verdict has not come yet, with its value.
    pub writing: Option<(InstallerTicket, u32)>,
    /// Model of the applier's generations: bumped by every accepted PUT verdict.
    pub gen: u32,
    /// The generation each PUT's verdict accepted (`None`: refused or no verdict yet).
    pub ticket_gens: Vec<(InstallerTicket, Option<u32>)>,
    /// Every generation the charger loop applied.
    pub applied_gens: Vec<u32>,
    /// PUTs staged so far.
    pub stages: usize,
    session: Option<Vec<u8>>,
    /// The client sends no token.
    pub anonymous: bool,
}

impl Rig {
    /// A claimed unit (PIN [`PIN`]); with `installer_ma`, commissioned at that maximum with the
    /// user limit at it; with `system`, that system record. Not started: see [`Rig::new`].
    pub fn bare(installer_ma: Option<u32>, system: Option<&SystemConfig>) -> Rig {
        let mut flash = BTreeMap::new();
        flash.insert(RecordKey::Credentials as u8, credentials());
        if let Some(max) = installer_ma {
            let installer = validate_installer(max, 1).expect("a valid maximum");
            flash.insert(
                RecordKey::Installer as u8,
                record(&Record::Installer(installer)),
            );
            flash.insert(
                RecordKey::User as u8,
                record(&Record::User(normal(max).into())),
            );
        }
        if let Some(system) = system {
            flash.insert(
                RecordKey::System as u8,
                record(&Record::System(system.clone())),
            );
        }
        Rig::boot(flash)
    }

    /// Restarted with every page that can be open, and a client without a token.
    pub fn with_every_page_open(&self) -> Rig {
        self.with_open_pages(Pages::ALL)
    }

    /// Restarted with only `open_pages` open, and a client without a token.
    pub fn with_open_pages(&self, open_pages: Pages) -> Rig {
        let mut flash = self.flash.clone();
        let credentials = flash[&(RecordKey::Credentials as u8)].as_slice();
        let choice = Credentials {
            open_pages,
            ..decode_credentials(credentials).expect("readable")
        };
        let choice = record(&Record::Credentials(choice));
        flash.insert(RecordKey::Credentials as u8, choice);
        Rig {
            anonymous: true,
            ..Rig::boot(flash)
        }
    }

    /// Nova boots from `flash`.
    pub fn boot(flash: BTreeMap<u8, Vec<u8>>) -> Rig {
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
            applier: Applier::new(
                config.accepted_installer_max_ma(),
                config.installer_phases(),
            ),
            auth: InstallerAuth::from_config(&config),
            slots: Box::leak(Box::new(Slots::new())),
            config,
            flash,
            channel: VecDeque::new(),
            in_flash: None,
            in_certificate: None,
            applied: Vec::new(),
            commissionings: Vec::new(),
            verdicts: Vec::new(),
            system_results: Vec::new(),
            mqtt_results: Vec::new(),
            completions: Vec::new(),
            shedding_results: Vec::new(),
            solar_results: Vec::new(),
            ap_password_results: Vec::new(),
            token_results: Vec::new(),
            energy: api::energy::EnergyResults::new(),
            writing: None,
            gen: 0,
            ticket_gens: Vec::new(),
            applied_gens: Vec::new(),
            stages: 0,
            session: None,
            anonymous: false,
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
        let header = (!self.anonymous).then(|| self.authorization());
        let req = Request {
            authorization: header.as_deref(),
            ..request(method, path, body)
        };
        let call = dispatch(&POLICY, &req)?;
        let access = match &call {
            Call::Installer(_, access) => *access,
            _ => Access::SESSION,
        };
        let authorized = self.auth.authorize(access, req.authorization, self.now())?;
        act(self, call, &authorized)
    }

    /// `PUT installer/limits` up to its staging; a refusal is rendered and checked.
    pub fn put_limits(&mut self, body: &str) -> Result<InstallerTicket, Exchange> {
        let staged = self.installer_call("PUT", LIMITS, body, |rig, call, authorized| {
            let Call::Installer(InstallerCall::PutLimits(gated), _) = call else {
                panic!("not the limits PUT")
            };
            let installer = gated.open(authorized)?;
            rig.stage_phases(installer.max_current_ma(), installer.phases())
        });
        staged.map_err(|e| {
            let ex = error_exchange(e);
            assert_declared("PUT", LIMITS, &ex);
            ex
        })
    }

    /// Stages a validated value as the flash-writer task does for a PUT (m2-phases-energy-meter
    /// D9).
    pub fn stage_phases(&mut self, max_ma: u32, phases: u8) -> Result<InstallerTicket, ApiError> {
        let installer = validate_installer(max_ma, phases).expect("validated by the router");
        let now = self.now();
        let ticket = self
            .applier
            .stage(&mut self.config, self.slots, now, installer)?;
        self.writing = Some((ticket, max_ma));
        self.ticket_gens.push((ticket, None));
        self.stages += 1;
        Ok(ticket)
    }

    /// The handler's poll; a finished PUT is rendered and checked against the contract.
    pub fn poll(&mut self, ticket: InstallerTicket) -> Option<Exchange> {
        match self.applier.poll_put(&self.config, ticket, self.now()) {
            PutPoll::Pending => None,
            PutPoll::Done(result) => {
                let ex = exchange(|b| render_put_limits(result, b));
                assert_declared("PUT", LIMITS, &ex);
                Some(ex)
            }
        }
    }

    /// Hands a completion to the applier. For a PUT's verdict, checks that it is the only one
    /// for its ticket, that a decrease (below the value accepted now) is never lost to a failed
    /// write (a factory reset drops queued jobs by design), and that a refusal changes nothing.
    fn deliver(&mut self, completion: Completion) {
        let now = self.now();
        let before = self.applier.accepted_max_ma();
        self.energy
            .completed(&completion, self.config.energy_meter());
        self.applier.completed(now, &completion);
        self.completions.push(completion);
        let ticket = match completion {
            Completion::InstallerStored { ticket, .. }
            | Completion::InstallerUnsaved { ticket, .. } => ticket,
            Completion::InstallerRefused { ticket, .. } => Some(ticket),
            other => {
                if let Some(r) = api::installer::system_result(&other) {
                    self.system_results.push(r);
                }
                if let Some(r) = api::mqtt::resource::mqtt_result(&other) {
                    self.mqtt_results.push(r);
                }
                if let Some(r) = api::installer::shedding_result(&other) {
                    self.shedding_results.push(r);
                }
                if let Some(r) = api::installer::solar_result(&other) {
                    self.solar_results.push(r);
                }
                if let Some(r) = api::installer::ap_password_result(&other) {
                    self.ap_password_results.push(r);
                }
                if let Some(r) = api::input_token::stored_result(&other) {
                    self.token_results.push(r);
                }
                None
            }
        };
        if let Some(ticket) = ticket {
            let (staged, max_ma) = self.writing.take().expect("a staged PUT");
            assert_eq!(ticket, staged, "one verdict per staged PUT");
            let after = self.applier.accepted_max_ma();
            if max_ma < before && !self.config.is_resetting() {
                assert_eq!(after, max_ma, "a decrease was lost: {completion:?}");
            }
            if matches!(completion, Completion::InstallerRefused { .. }) {
                assert_eq!(after, before, "a refused write changed the accepted value");
            } else {
                self.gen = self.gen.wrapping_add(1);
                let entry = self.ticket_gens.iter_mut().find(|(t, _)| *t == ticket);
                entry.expect("a staged ticket").1 = Some(self.gen);
            }
            self.verdicts.push(completion);
        }
    }

    /// The flash writer starts its next step, if one is due and none is in flight. A report is
    /// delivered at once. False when nothing happened.
    pub fn flash_start(&mut self) -> bool {
        if self.in_flash.is_some() || self.in_certificate.is_some() {
            return false;
        }
        match self.config.poll_write(self.now()) {
            Some(Step::History(op)) => panic!("no history here: {op:?}"),
            Some(Step::Certificate(op)) => {
                self.in_certificate = Some(op);
                true
            }
            Some(Step::Run(op)) => {
                self.in_flash = Some(op);
                true
            }
            Some(Step::Report(c)) => {
                self.deliver(c);
                true
            }
            None => false,
        }
    }

    /// The operation in flight succeeds or fails on flash. False when none is in flight.
    pub fn flash_end(&mut self, ok: bool) -> bool {
        if let Some(op) = self.in_certificate.take() {
            // After a failure nothing is marked.
            let verdict = ok && !matches!(op, CertificateOp::Check);
            if let Some(c) = self.config.done_certificate(self.now(), op, verdict) {
                self.deliver(c);
            }
            return true;
        }
        let Some(op) = self.in_flash.take() else {
            return false;
        };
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
        if let Some(c) = self
            .config
            .done(self.now(), op.key(), OpResult::unlatched(ok))
        {
            self.deliver(c);
        }
        true
    }

    /// One whole turn of the flash writer. False when nothing was due.
    pub fn flash(&mut self, ok: bool) -> bool {
        let started = self.flash_start();
        self.flash_end(ok) || started
    }

    /// Runs the flash writer until nothing is due now.
    pub fn flash_all(&mut self, ok: bool) {
        // The longest: an Off, then a factory reset of the ten records.
        for _ in 0..13 {
            if !self.flash(ok) {
                return;
            }
        }
        panic!("the flash writer never settled");
    }

    /// The submit task: a doorbell `poll_submit` rings goes into the channel.
    pub fn submit(&mut self) {
        if let Some(d) = self.applier.poll_submit(self.now()) {
            self.channel.push_back(d);
        }
    }

    /// The charger loop takes one doorbell. `None` when the channel is empty. Checks that only
    /// the latest accepted value is applied, that no value runs above the stored one (so an
    /// increase runs only once stored; not checked while a factory reset erases), and records
    /// what a commissioning sets.
    pub fn core_run(&mut self) -> Option<bool> {
        let d = self.channel.pop_front()?;
        let latest = self.applier.accepted_max_ma();
        let stored = self.stored_installer();
        let latched = self.slots.is_latched();
        assert!(
            latched || !self.config.is_resetting(),
            "a reset runs without the latch"
        );
        let running = self.running_ma();
        let Rig {
            applier,
            slots,
            h,
            applied,
            commissionings,
            ..
        } = self;
        let ran = applier.run(d, slots, |s| {
            // Under a factory reset's latch only the protective direction runs.
            assert!(
                !latched || (!s.commissioning() && s.max_ma() <= running),
                "{} mA (commissioning: {}) ran above {running} mA under the latch",
                s.max_ma(),
                s.commissioning()
            );
            assert_eq!(s.max_ma(), latest, "a superseded value reached the charger");
            // An increase never runs before it is stored: nothing runs above the flash.
            assert!(
                stored.map_or(latched, |m| s.max_ma() <= m),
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
        });
        if ran {
            self.applied_gens.push(self.gen);
        }
        Some(ran)
    }

    /// Submit and run until nothing is pending (the charger loop is not stalled), or only an
    /// increase or a commissioning that a factory reset's latch holds back. A doorbell that
    /// was lost is rung again after [`RESUBMIT_MS`].
    pub fn apply_all(&mut self) {
        for _ in 0..20 {
            self.submit();
            if self.core_run().is_none() {
                let held =
                    self.slots.is_latched() && self.applier.accepted_max_ma() > self.running_ma();
                if !self.applier.apply_pending() || held {
                    return;
                }
                self.h.jump(RESUBMIT_MS);
            }
        }
        panic!("the submit path never settled");
    }

    /// A handler's answer, checked against the model: 200 only if its generation ran, 504 only
    /// if it did not (or its outcome was dropped after [`KEPT_PUTS`] later PUTs), 503 only for a
    /// refused write. `stage_no` is `stages` right after its stage.
    pub fn check_answer(
        &self,
        ticket: InstallerTicket,
        stage_no: usize,
        result: Result<LimitsView, ApiError>,
    ) {
        let gen = self
            .ticket_gens
            .iter()
            .find(|(t, _)| *t == ticket)
            .and_then(|(_, g)| *g);
        let ran = gen.is_some_and(|g| self.applied_gens.contains(&g));
        let evicted = self.stages - stage_no >= KEPT_PUTS;
        match result {
            Ok(_) => assert!(ran, "200 for a generation that never ran"),
            Err(ApiError::StoredApplyPending) => {
                assert!(gen.is_some() || evicted, "504 for a refused write");
                assert!(!ran || evicted, "504 for a generation that ran");
            }
            Err(ApiError::StorageError) => assert!(gen.is_none(), "503 for an accepted value"),
            Err(e) => panic!("unexpected answer {e:?}"),
        }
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
                let Call::Installer(InstallerCall::GetLimits(gated), _) = call else {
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
    format!(
        r#"{{"max_current_ma":{max},"phases":1,"phases_defaulted":false,"saved":{saved},"apply_pending":false}}"#
    )
}

fn put(max: u32) -> String {
    format!(r#"{{"max_current_ma":{max},"phases":1}}"#)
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
        r#"{"max_current_ma":32000,"phases":1,"phases_defaulted":false,"saved":true,"apply_pending":true}"#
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

/// The firmware's PUT lock ends at the verdict (design D5): `awaiting_verdict` is true from the
/// stage to the completion carrying the ticket, whatever the verdict.
#[test]
fn awaiting_verdict_ends_with_the_completion() {
    let mut rig = Rig::new(Some(16_000), None);
    let ticket = rig.put_limits(&put(20_000)).expect("staged");
    assert!(rig.applier.awaiting_verdict(ticket));
    rig.flash_all(true);
    assert!(!rig.applier.awaiting_verdict(ticket), "stored: verdict in");
    assert_eq!(
        rig.applier.poll_put(&rig.config, ticket, rig.now()),
        PutPoll::Pending
    );
    rig.apply_all();

    let refused = rig.put_limits(&put(32_000)).expect("staged");
    assert!(rig.applier.awaiting_verdict(refused));
    rig.flash_all(false);
    assert!(
        !rig.applier.awaiting_verdict(refused),
        "refused: verdict in"
    );
}

fn limits_body_null() -> String {
    r#"{"max_current_ma":null,"phases":1,"phases_defaulted":false,"saved":true,"apply_pending":false}"#
        .to_owned()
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
        storage_read_only: false,
        last_update_failed: false,
        safety_check_disabled: false,
        pin_status: rig.config.pin_status(),
        commissioned: rig.config.is_commissioned(),
        firmware_update: None,
        warnings: rig.config.warnings(),
        limits_rev: 0,
        system_rev: 0,
        shedding_rev: 0,
        shedding: api::state::SheddingView::EMPTY,
        solar_rev: 0,
        solar: api::state::SolarView::EMPTY,
        session_limit: None,
        schedule_enabled: false,
        schedule_rev: 0,
        schedule: api::state::ScheduleView::EMPTY,
        vehicle: api::state::VehicleView::EMPTY,
        energy: Default::default(),
        rfid: api::state::RfidView::FREE,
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
    assert!(
        !rig.channel.is_empty(),
        "doorbells rung while 32000 was pending"
    );
    assert_eq!(rig.poll(second), None);
    // The loop resumes: the first doorbell applies the value accepted now, 16000.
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
            .done(rig.now(), retry.key(), OpResult::unlatched(retry_ok))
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

#[test]
fn a_put_during_the_reset_pausing_phase_is_busy() {
    let mut rig = Rig::new(Some(32_000), None);
    let before = (*rig.h.ch.config(), rig.h.ch.settings());
    // The reset's pause holds the latch; the config manager is not resetting yet.
    let (hold, _pending, _queued) = rig
        .slots
        .submit_exclusive(Command::SetMode(Mode::Off), rig.now())
        .expect("latched");
    assert!(!rig.config.is_resetting());
    let ex = rig.put_limits(&put(16_000)).expect_err("busy");
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"busy"}}"#)
    );
    assert!(!rig.flash(true), "nothing staged");
    rig.apply_all();
    assert!(rig.applied.is_empty());
    assert_eq!(
        (*rig.h.ch.config(), rig.h.ch.settings()),
        before,
        "nothing changed in the charger"
    );
    drop(hold);
    let ex = rig.put_through(&put(16_000), true);
    assert_eq!(ex.body, limits_body(16_000, true));
}

#[test]
fn a_doorbell_during_the_latch_applies_a_decrease_only() {
    // Safety review: a smaller breaker. The stored decrease runs even if a factory reset
    // latches between the ring and the charger loop's run.
    let mut rig = Rig::new(Some(32_000), None);
    let ticket = rig.put_limits(&put(16_000)).expect("staged");
    rig.flash_all(true);
    rig.submit();
    let hold = rig
        .slots
        .submit_exclusive(Command::SetMode(Mode::Off), rig.now())
        .expect("latched");
    assert_eq!(
        rig.core_run(),
        Some(true),
        "the decrease runs under the latch"
    );
    assert_eq!(rig.running_ma(), 16_000);
    assert!(!rig.applier.apply_pending());
    assert_eq!(
        rig.poll(ticket).expect("done").body,
        limits_body(16_000, true)
    );
    drop(hold);

    // An increase stored before the latch waits for its release.
    let ticket = rig.put_limits(&put(40_000)).expect("staged");
    rig.flash_all(true);
    rig.submit();
    let hold = rig
        .slots
        .submit_exclusive(Command::SetMode(Mode::Off), rig.now())
        .expect("latched");
    assert_eq!(rig.core_run(), Some(false), "no increase under the latch");
    assert_eq!(rig.running_ma(), 16_000);
    assert!(rig.applier.apply_pending(), "the increase stays pending");
    // Rung again after RESUBMIT_MS, still nothing while latched.
    rig.h.jump(RESUBMIT_MS);
    rig.submit();
    assert_eq!(rig.core_run(), Some(false));
    // Past its deadline the handler answers 504: stored, apply pending.
    rig.h.jump(1);
    assert_eq!(rig.poll(ticket).expect("done").body, APPLY_PENDING);
    // The reset ended without erasing: the increase, still accepted, applies.
    drop(hold);
    rig.apply_all();
    assert_eq!(rig.applied, [16_000, 40_000]);
    assert_eq!(rig.running_ma(), 40_000);
}

#[test]
fn a_commissioning_waits_for_the_latch() {
    let mut rig = Rig::new(None, None);
    let ticket = rig.put_limits(&put(24_000)).expect("staged");
    rig.flash_all(true);
    rig.submit();
    let hold = rig
        .slots
        .submit_exclusive(Command::SetMode(Mode::Off), rig.now())
        .expect("latched");
    let permanent = rig.h.ch.settings().permanent_ma;
    assert_eq!(
        rig.core_run(),
        Some(false),
        "no SetPermanentLimit under the latch"
    );
    assert_eq!(rig.h.ch.settings().permanent_ma, permanent);
    assert!(rig.commissionings.is_empty());
    drop(hold);
    rig.apply_all();
    assert_eq!(rig.commissionings, [(24_000, 24_000)]);
    assert_eq!(
        rig.poll(ticket).expect("done").body,
        limits_body(24_000, true)
    );
}

#[test]
fn a_lost_doorbell_is_rung_again_and_applies_the_latest_value() {
    let mut rig = Rig::new(Some(32_000), None);
    let ticket = rig.put_limits(&put(16_000)).expect("staged");
    rig.flash_all(true);
    rig.submit();
    assert_eq!(rig.channel.len(), 1);
    rig.channel.clear(); // lost on its way to the charger loop
    rig.submit();
    assert!(rig.channel.is_empty(), "not rung again before RESUBMIT_MS");
    rig.h.jump(RESUBMIT_MS);
    rig.submit();
    assert_eq!(rig.channel.len(), 1, "rung again");
    // The loop stalls: rung once more, so two doorbells wait. The second finds nothing to do.
    rig.h.jump(RESUBMIT_MS);
    rig.submit();
    assert_eq!(rig.channel.len(), 2);
    assert_eq!(rig.core_run(), Some(true));
    assert_eq!(rig.core_run(), Some(false));
    assert_eq!(rig.applied, [16_000]);
    let ex = rig.poll(ticket).expect("done");
    assert_eq!(ex.body, limits_body(16_000, true));
}

#[test]
fn a_handler_whose_value_ran_gets_200_after_a_later_put() {
    // Code review C1: A's 16000 runs, B stages 20000 before A polls.
    let mut rig = Rig::new(Some(32_000), None);
    let a = rig.put_limits(&put(16_000)).expect("staged");
    rig.flash_all(true);
    rig.apply_all();
    let b = rig.put_limits(&put(20_000)).expect("staged");
    rig.flash_all(true);
    assert_eq!(rig.poll(a).expect("done").body, limits_body(16_000, true));
    rig.apply_all();
    assert_eq!(rig.poll(b).expect("done").body, limits_body(20_000, true));
}

#[test]
fn a_handler_superseded_before_its_value_ran_gets_504_at_once() {
    let mut rig = Rig::new(Some(32_000), None);
    let a = rig.put_limits(&put(16_000)).expect("staged");
    rig.flash_all(true);
    let b = rig.put_limits(&put(20_000)).expect("staged");
    rig.flash_all(true);
    // Within A's 1000 ms, and nothing ran: A's value never will.
    assert_eq!(rig.poll(a).expect("done").body, APPLY_PENDING);
    rig.apply_all();
    assert_eq!(rig.applied, [20_000]);
    assert_eq!(rig.poll(b).expect("done").body, limits_body(20_000, true));
}

// ---- proptest: two sessions, write failures, retries, stalls, lost doorbells, reset ----

#[derive(Debug, Clone)]
enum Action {
    Put {
        session: usize,
        max_ma: u32,
        /// 1 or 3 (m2-phases-energy-meter D9).
        phases: u8,
    },
    /// The image is marked: no write of the limits waits for it.
    Mark,
    Poll {
        session: usize,
    },
    Cancel {
        session: usize,
    },
    /// A whole flash operation.
    Flash {
        ok: bool,
    },
    /// The flash writer starts an operation; it stays in flight until `FlashEnd`.
    FlashStart,
    FlashEnd {
        ok: bool,
    },
    Advance {
        ms: u64,
    },
    Submit,
    CoreRun,
    /// The doorbell at the head of the channel is lost.
    LoseDoorbell,
    /// A factory reset starts: it takes the latch (if the pause did not already) and keeps it
    /// until the restart; queued jobs are refused, the records are erased.
    FactoryReset,
    /// A factory reset's pause takes the command-path latch.
    Latch,
    /// The pause ends without erasing: the latch is released (not once the erase runs).
    Unlatch,
}

fn action() -> impl Strategy<Value = Action> {
    let max = prop::sample::select(vec![
        6_000u32, 8_000, 16_000, 20_000, 24_000, 32_000, 40_000,
    ]);
    prop_oneof![
        3 => (0..2usize, max, prop::sample::select(vec![1u8, 3]))
            .prop_map(|(session, max_ma, phases)| Action::Put { session, max_ma, phases }),
        1 => Just(Action::Mark),
        2 => (0..2usize).prop_map(|session| Action::Poll { session }),
        1 => (0..2usize).prop_map(|session| Action::Cancel { session }),
        2 => any::<bool>().prop_map(|ok| Action::Flash { ok }),
        2 => Just(Action::FlashStart),
        2 => any::<bool>().prop_map(|ok| Action::FlashEnd { ok }),
        2 => prop::sample::select(vec![10u64, 500, RETRY_MS, APPLY_TIMEOUT_MS + 1])
            .prop_map(|ms| Action::Advance { ms }),
        2 => Just(Action::Submit),
        2 => Just(Action::CoreRun),
        1 => Just(Action::LoseDoorbell),
        1 => Just(Action::Latch),
        1 => Just(Action::Unlatch),
    ]
}

/// Actions, with a factory reset inserted at one point in a quarter of the cases.
fn actions() -> impl Strategy<Value = Vec<Action>> {
    let reset_at = prop_oneof![3 => Just(None), 1 => (0..60usize).prop_map(Some)];
    (prop::collection::vec(action(), 1..60), reset_at).prop_map(|(mut actions, at)| {
        if let Some(at) = at {
            actions.insert(at.min(actions.len()), Action::FactoryReset);
        }
        actions
    })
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
    // Exactly one apply sets the user limit: the flag is cleared by it, so later installer
    // changes never override the user's limit again.
    prop_assert_eq!(rig.commissionings.len(), usize::from(commissioned));
    Ok(())
}

/// A waiting PUT handler: its ticket, its value and `stages` right after its stage.
type Handler = (InstallerTicket, u32, usize);

fn answer(rig: &Rig, handler: Handler, result: Result<LimitsView, ApiError>) {
    let (ticket, max_ma, stage_no) = handler;
    let ex = exchange(|b| render_put_limits(result, b));
    assert_declared("PUT", LIMITS, &ex);
    rig.check_answer(ticket, stage_no, result);
    if let Ok(view) = result {
        assert_eq!(view.max_current_ma, Some(max_ma));
    }
}

fn run_actions(initial: Option<u32>, actions: &[Action]) -> Result<(), TestCaseError> {
    let mut rig = Rig::bare(initial, None);
    let mut handlers: [Option<Handler>; 2] = [None, None];
    let mut latch = None;
    for a in actions {
        match *a {
            Action::Put {
                session,
                max_ma,
                phases,
            } => {
                if handlers[session].is_some() {
                    continue;
                }
                let writing = rig.writing.is_some();
                let resetting = rig.config.is_resetting() || rig.slots.is_latched();
                match rig.stage_phases(max_ma, phases) {
                    Ok(ticket) => {
                        prop_assert!(!writing && !resetting);
                        handlers[session] = Some((ticket, max_ma, rig.stages));
                    }
                    Err(e) => {
                        prop_assert!(e == ApiError::Busy && (writing || resetting), "{:?}", e);
                        let ex = error_exchange(e);
                        assert_declared("PUT", LIMITS, &ex);
                    }
                }
                // A job is never queued to wait for the mark.
                prop_assert!(!rig.config.writes_wait_for_mark());
            }
            Action::Mark => rig.config.image_confirmed(),
            Action::Poll { session } => {
                let Some(handler) = handlers[session] else {
                    continue;
                };
                if let PutPoll::Done(result) =
                    rig.applier.poll_put(&rig.config, handler.0, rig.now())
                {
                    handlers[session] = None;
                    answer(&rig, handler, result);
                }
            }
            Action::Cancel { session } => handlers[session] = None,
            Action::Flash { ok } => {
                rig.flash(ok);
            }
            Action::FlashStart => {
                rig.flash_start();
            }
            Action::FlashEnd { ok } => {
                rig.flash_end(ok);
            }
            Action::Advance { ms } => rig.h.jump(ms),
            Action::Submit => rig.submit(),
            Action::CoreRun => {
                rig.core_run();
            }
            Action::LoseDoorbell => {
                rig.channel.pop_front();
            }
            Action::FactoryReset => {
                if latch.is_none() {
                    latch = rig
                        .slots
                        .submit_exclusive(Command::SetMode(Mode::Off), rig.now());
                }
                prop_assert!(latch.is_some());
                rig.config.factory_reset(rig.now());
            }
            Action::Latch => {
                if latch.is_none() {
                    latch = rig
                        .slots
                        .submit_exclusive(Command::SetMode(Mode::Off), rig.now());
                }
            }
            Action::Unlatch => {
                if !rig.config.is_resetting() {
                    latch = None;
                }
            }
        }
    }
    // Replies drain: the charger loop runs whatever is pending, nothing else changes. Not
    // during a reset: its erases break "accepted ≤ stored" until the restart. A pause that
    // erased nothing ends and releases the latch.
    if !rig.config.is_resetting() {
        latch = None;
        rig.apply_all();
        check_converged(&rig)?;
    }
    // The flash recovers: the write in flight succeeds, retries and queued writes end, a
    // reset runs to its end.
    rig.flash_end(true);
    for _ in 0..20 {
        rig.flash_all(true);
        match rig.config.next_deadline_ms() {
            Some(t) if t > rig.now() => rig.h.jump(t - rig.now()),
            _ => break,
        }
    }
    rig.apply_all();
    if rig.slots.is_latched() {
        // A decrease ran under the latch; only an increase or a commissioning waits.
        prop_assert!(
            rig.running_ma() <= rig.applier.accepted_max_ma(),
            "{} mA runs above the accepted {} mA under the latch",
            rig.running_ma(),
            rig.applier.accepted_max_ma()
        );
        // A value held back by the latch is answered at its timeout.
        rig.h.jump(APPLY_TIMEOUT_MS + 1);
    }
    // Every staged ticket got exactly one verdict (`deliver` refuses a second), and every
    // waiting handler has its answer now, without waiting for its timeout.
    prop_assert!(rig.writing.is_none(), "a staged PUT got no verdict");
    for handler in handlers.into_iter().flatten() {
        match rig.applier.poll_put(&rig.config, handler.0, rig.now()) {
            PutPoll::Done(result) => answer(&rig, handler, result),
            PutPoll::Pending => prop_assert!(false, "a handler waits after the drain"),
        }
    }
    if rig.config.is_resetting() {
        prop_assert!(rig.config.reset_complete(), "the reset never finished");
        // Nova restarts from the erased flash: a fresh unit, without the latch.
        drop(latch);
        let rig = Rig::boot(rig.flash.clone());
        prop_assert_eq!(rig.stored_installer(), None);
        check_converged(&rig)?;
        return Ok(());
    }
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
        actions in actions(),
    ) {
        run_actions(initial, &actions)?;
    }
}

/// The review cases as action scripts, so the proptest's oracle is shown to cover them.
#[test]
fn review_cases_through_the_proptest_oracle() {
    use Action::*;
    let put = |session, max_ma| Put {
        session,
        max_ma,
        phases: 1,
    };
    let mut cases: Vec<(Option<u32>, Vec<Action>)> = vec![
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
        // B: 32000 waits for a stalled loop, 16000 fails (unsaved decrease).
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
        // A lost doorbell while a decrease waits.
        (
            Some(32_000),
            vec![
                put(0, 16_000),
                Flash { ok: true },
                Submit,
                LoseDoorbell,
                Submit,
            ],
        ),
        // A factory reset drops a queued PUT: its handler gets 503, the unit restarts fresh.
        (
            Some(32_000),
            vec![
                put(0, 16_000),
                FactoryReset,
                Flash { ok: true },
                Poll { session: 0 },
            ],
        ),
    ];
    // A with the retry in flight when the PUT is staged, the retry succeeding or failing.
    for ok in [true, false] {
        cases.push((
            Some(32_000),
            vec![
                put(0, 16_000),
                Flash { ok: false },
                Advance { ms: RETRY_MS },
                FlashStart,
                put(1, 20_000),
                FlashEnd { ok },
                Flash { ok: true },
            ],
        ));
    }
    for (initial, actions) in cases {
        run_actions(initial, &actions).unwrap_or_else(|e| panic!("{actions:?}: {e}"));
    }
}

/// m2-phases-energy-meter D9 (task 2.2): once stored, before the image mark too, the phase count
/// reaches the charger with the maximum; an unsaved decrease runs with the stored phase count.
#[test]
fn stored_phase_count_reaches_the_charger() {
    let mut rig = Rig::new(Some(32_000), None);
    assert!(!rig.config.is_image_confirmed());
    rig.stage_phases(32_000, 3).expect("staged");
    rig.flash_all(true);
    rig.apply_all();
    assert_eq!(rig.h.ch.config().installer_phases, 3);
    assert_eq!(rig.applier.accepted_phases(), 3);
    // A single-phase decrease whose write fails runs at once, still three-phase.
    rig.stage_phases(16_000, 1).expect("staged");
    assert!(rig.flash(false));
    rig.apply_all();
    assert_eq!(rig.h.ch.config().installer_max_ma, 16_000);
    assert_eq!(rig.h.ch.config().installer_phases, 3);
    assert_eq!(rig.config.installer_phases(), 3);
    // A phase-only PUT whose write fails is refused: nothing applies, still single-phase.
    let mut rig = Rig::new(Some(32_000), None);
    let ticket = rig.stage_phases(32_000, 3).expect("staged");
    assert!(rig.flash(false));
    assert_eq!(
        rig.verdicts,
        [Completion::InstallerRefused {
            ticket,
            max_ma: 32_000
        }]
    );
    rig.apply_all();
    assert_eq!(rig.poll(ticket).map(|ex| ex.status), Some(503));
    assert!(rig.applied.is_empty(), "nothing applied");
    assert_eq!(rig.applier.accepted_phases(), 1);
    assert_eq!(rig.h.ch.config().installer_phases, 1);
    assert_eq!(rig.config.installer_phases(), 1);
    assert!(!rig.config.warnings().installer_not_saved);
}

// ---- m2-phases-energy-meter 4.2: the phase count --------------------------------------------

fn put_phases(max: u32, phases: u32) -> String {
    format!(r#"{{"max_current_ma":{max},"phases":{phases}}}"#)
}

/// A unit whose installer record is damaged, booted and settled: its phase count reads defaulted.
pub fn unreadable_unit() -> Rig {
    let mut flash = Rig::bare(Some(32_000), None).flash;
    let bytes = flash
        .get_mut(&(RecordKey::Installer as u8))
        .expect("an installer record");
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    let mut rig = Rig::boot(flash);
    rig.h.start();
    rig.h.advance(65_000);
    assert!(rig.config.warnings().installer_unreadable);
    rig
}

#[test]
fn scenario_read_the_limits() {
    let mut flash = Rig::bare(Some(32_000), None).flash;
    let installer = Record::Installer(validate_installer(32_000, 3).expect("valid"));
    flash.insert(RecordKey::Installer as u8, record(&installer));
    let mut rig = Rig::boot(flash);
    rig.h.start();
    let ex = rig.get_limits();
    sample("InstallerLimits", "three_phase", &ex);
    assert_eq!(
        ex.body,
        r#"{"max_current_ma":32000,"phases":3,"phases_defaulted":false,"saved":true,"apply_pending":false}"#
    );
}

#[test]
fn scenario_defaulted_phase_count() {
    let mut rig = unreadable_unit();
    assert_eq!(rig.config.installer_phases(), 1);
    assert!(rig.config.installer_phases_defaulted());
    let ex = rig.get_limits();
    sample("InstallerLimits", "defaulted_phases", &ex);
    assert_eq!(
        ex.body,
        r#"{"max_current_ma":null,"phases":1,"phases_defaulted":true,"saved":true,"apply_pending":false}"#
    );
    // A PUT stored after the mark is the installer's choice.
    rig.config.image_confirmed();
    let ex = rig.put_through(&put_phases(32_000, 1), true);
    assert_eq!((ex.status, ex.body), (200, limits_body(32_000, true)));
    assert_eq!(rig.get_limits().body, limits_body(32_000, true));
}

#[test]
fn scenario_three_phase_before_the_image_mark() {
    let mut rig = Rig::new(Some(32_000), None);
    assert!(!rig.config.is_image_confirmed());
    let ex = rig.put_through(&put_phases(16_000, 3), true);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (
            200,
            r#"{"max_current_ma":16000,"phases":3,"phases_defaulted":false,"saved":true,"apply_pending":false}"#
        )
    );
    assert_eq!(rig.running_ma(), 16_000);
    assert_eq!(rig.h.ch.config().installer_phases, 3);
    // Stored: a restart reads the same.
    let rig = Rig::boot(rig.flash.clone());
    assert_eq!(rig.config.accepted_installer_max_ma(), 16_000);
    assert_eq!(rig.config.installer_phases(), 3);
}

/// evolve-nvs-config D4: the previous image may still read the record that this one cannot.
#[test]
fn scenario_unreadable_record_before_the_image_mark() {
    let mut rig = unreadable_unit();
    let flash = rig.flash.clone();
    for phases in [1, 3] {
        let ex = rig
            .put_limits(&put_phases(16_000, phases))
            .expect_err("refused before the mark");
        sample("InstallerLimits", "image_not_confirmed", &ex);
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (409, r#"{"error":{"code":"image_not_confirmed"}}"#)
        );
    }
    assert_eq!(rig.stages, 0, "never staged");
    assert!(!rig.flash(true), "nothing queued");
    rig.apply_all();
    assert_eq!(rig.flash, flash, "nothing stored");
    assert_eq!(rig.applier.accepted_max_ma(), 0);
}

#[test]
fn scenario_put_without_a_phase_count_on_a_commissioned_unit() {
    let mut rig = Rig::new(Some(32_000), None);
    let ex = rig
        .put_limits(&put(16_000).replace(r#","phases":1"#, ""))
        .expect_err("refused");
    sample("InstallerLimits", "missing_phases", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (400, r#"{"error":{"code":"invalid_body"}}"#)
    );
    assert_eq!(rig.stages, 0);
    rig.flash_all(true);
    rig.apply_all();
    assert_eq!(rig.stored_installer(), Some(32_000));
    assert_eq!(rig.running_ma(), 32_000);
    assert_eq!(rig.applier.accepted_phases(), 1);
}

#[test]
fn scenario_commissioning_without_a_phase_count() {
    let mut rig = Rig::new(None, None);
    let ex = rig
        .put_limits(r#"{"max_current_ma":32000}"#)
        .expect_err("refused");
    assert_eq!(ex.status, 400);
    rig.flash_all(true);
    rig.apply_all();
    assert_eq!(rig.stored_installer(), None, "nothing stored");
    assert!(rig.applied.is_empty());
    assert_eq!(rig.running_ma(), 0, "the gate stays closed");
}

#[test]
fn scenario_invalid_phase_count() {
    let mut rig = Rig::new(Some(32_000), None);
    for phases in [2, 0, 4, 256] {
        let ex = rig
            .put_limits(&put_phases(32_000, phases))
            .expect_err("refused");
        if phases == 2 {
            sample("InstallerLimits", "invalid_phases", &ex);
        }
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (
                422,
                r#"{"error":{"code":"invalid_field","field":"phases","allowed":[1,3]}}"#
            ),
            "{phases}"
        );
    }
    assert_eq!(rig.stages, 0);
    rig.flash_all(true);
    rig.apply_all();
    assert!(rig.applied.is_empty(), "nothing applied");
    assert_eq!(rig.applier.accepted_phases(), 1);
}

#[test]
fn an_unsaved_decrease_shows_the_stored_phase_count() {
    // Spec is silent on signalling it: the 200 carries `saved: false` and the count in force,
    // which is the stored one (D9: `phases` is persist-then-apply).
    let mut rig = Rig::new(Some(32_000), None);
    let ex = rig.put_through(&put_phases(16_000, 3), false);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert_eq!(
        ex.body,
        r#"{"max_current_ma":16000,"phases":1,"phases_defaulted":false,"saved":false,"apply_pending":false}"#
    );
    assert_eq!(rig.h.ch.config().installer_phases, 1);
}
