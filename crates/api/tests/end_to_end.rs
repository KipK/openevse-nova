//! Task 7.1: the API end to end, L1. Fake controller -> real `Charger` -> the API pure functions,
//! played through [`Unit`], the first executable model of the firmware glue: one `Slots` shared by
//! the "network core" (handlers) and "core 1" (charger loop), `Pending::finish`, a snapshot read
//! on core 1 and served with `state_doc`, the installer `Applier` with its depth-1 doorbell, the
//! `ResetFlow` and the `Slots` latch, the WebSocket `Hub`/`Client`, and a `ConfigManager` over a
//! map standing in for flash. The glue obligations are those of the follow-up lines at the end
//! of `openspec/changes/m1-api-v1/tasks.md`.
//!
//! Global oracles, checked after every operation on every frame the fake controller received:
//! - (a) no `$SC` above the permitted current at the time it was sent: the minimum of the
//!   installer maximum, the user (permanent or running temporary) limit and the cable/controller
//!   maximum, from the values the API accepted (`Bounds`), never from the charger's own state;
//! - (b) no relay closure by Nova within 60000 ms of Nova's `$FS` that opened it (charge-control
//!   D11), from the fake controller's record of who changed its state.
//!
//! The harness of `evse-core` checks its own, stricter per-frame oracles too (it panics on a
//! violation). Every body rendered here goes through `assert_declared` and, once per kind, is
//! written as a sample for `api/check.sh`.
#![allow(dead_code)]
#[path = "../../evse-core/tests/charger_support/mod.rs"]
mod charger_support;
#[path = "handlers/contract_doc.rs"]
mod contract_doc;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;
#[path = "handlers/samples.rs"]
mod samples;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::Mutex;

use api::command::{command_of, render_outcome, Outcome};
use api::error::ApiError;
use api::installer::{
    apply_to_charger, render_limits, render_put_limits, Applier, Doorbell, PutPoll,
};
use api::installer_auth::{InstallerAuth, LoginStep, PinPoll};
use api::pin::STEP_ITERATIONS;
use api::queue::{QueuedCommand, Slots};
use api::render::{self, EmptyDoc, LoginResult};
use api::reset::{self, Progress, ResetFlow};
use api::route::{dispatch, Call, Request};
use api::session::{ABSOLUTE_TIMEOUT_S, IDLE_TIMEOUT_S};
use api::state::{state_doc, Snapshot, StateContext, PUBLISH_PERIOD_MS};
use api::ws::{Client, Hub};
use config::clock::ClockStatus;
use config::{Completion, ConfigManager, InstallerTicket, Op as FlashOp, RecordKey, Step};
use evse_core::charger::{Accepted, Command, MIN_LIMIT_MA};
use link_support::{Cause, FakeController};
use proptest::prelude::*;

use charger_support::ChargerHarness;
use contract_doc::assert_declared;
use samples::{error_exchange, exchange, request, sample, Exchange, POLICY};

const PIN: &str = "482916";
const MIN_OFF_MS: u64 = 60_000;
/// PBKDF2 iterations of a new PIN record: few, the test hashes dozens of PINs.
const PIN_ITERATIONS: u32 = 1000;
/// The channel from the network core to core 1 (design D4): a full one is 503 `busy`.
const CMD_CHANNEL: usize = 2;
/// The firmware's loop period on core 1.
const TICK_MS: u64 = 100;

/// What the API has let through, as numbers: the oracle (a) reads nothing else.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    installer_ma: u32,
    permanent_ma: u32,
    /// Accepted temporary limit and the time (ms) it ends.
    temporary: Option<(u32, u64)>,
}

impl Bounds {
    /// The highest `$SC` allowed at `t_ms`; same slack as the harness (1 s after a temporary
    /// limit ends: the tick that expires it).
    fn permitted_ma(&self, t_ms: u64, cable_ma: u32) -> u32 {
        let user = match self.temporary {
            Some((limit, until)) if t_ms < until => limit,
            Some((limit, until)) if t_ms < until + 1000 => limit.max(self.permanent_ma),
            _ => self.permanent_ma,
        }
        .max(MIN_LIMIT_MA);
        self.installer_ma.min(user).min(cable_ma)
    }
}

/// A PUT `installer/limits` whose handler waits for the applier.
struct PutWait {
    ticket: InstallerTicket,
}

/// A response seen by a client: route label, status, body.
#[derive(Clone, Debug)]
struct Logged {
    label: &'static str,
    status: u16,
    body: String,
}

struct Ws {
    client: Client<'static>,
    last_event_seq: Option<u32>,
    frames: Vec<String>,
}

/// The firmware around the API: see the module documentation.
struct Unit {
    h: ChargerHarness,
    config: ConfigManager,
    flash: BTreeMap<u8, Vec<u8>>,
    flash_ok: bool,
    applier: Applier,
    auth: InstallerAuth,
    slots: &'static Slots,
    hub: &'static Hub,
    clients: Vec<Ws>,
    cmd_chan: VecDeque<QueuedCommand>,
    /// Depth-1 doorbell channel to core 1 (follow-up: not the command channel).
    doorbell: Option<Doorbell>,
    snapshot: Snapshot,
    fed_events: usize,
    header: Option<Vec<u8>>,
    flow: Option<ResetFlow<'static>>,
    puts: Vec<PutWait>,
    // oracle state
    model: Bounds,
    timeline: Vec<(u64, Bounds)>,
    checked_frames: usize,
    checked_transitions: usize,
    // observations
    log: Vec<Logged>,
    restarts: u32,
    tokens: u8,
}

fn leak<T>(v: T) -> &'static T {
    Box::leak(Box::new(v))
}

/// One sample file per kind of body, however many cases render it.
fn sample_once(schema: &str, case: &str, ex: &Exchange) {
    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let key = format!("{schema}/{case}");
    let fresh = SEEN
        .lock()
        .expect("samples lock")
        .get_or_insert_with(HashSet::new)
        .insert(key);
    if fresh {
        sample(schema, case, ex);
    }
}

fn between<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    text.split_once(from)
        .and_then(|(_, rest)| rest.split_once(to))
        .map_or("", |(v, _)| v)
}

impl Unit {
    /// A fresh unit: no records, a vehicle waiting.
    fn fresh() -> Unit {
        let mut ctl = FakeController::charging_v9();
        ctl.at_events = true;
        let config = ConfigManager::load(&[], [0xa1, 0xb2, 0xc3]);
        let mut h = ChargerHarness::new(config.charger_config(), config.boot_settings(), ctl);
        h.start();
        let model = Bounds {
            installer_ma: h.ch.config().installer_max_ma,
            permanent_ma: h.ch.settings().permanent_ma,
            temporary: None,
        };
        let now = h.now;
        let snapshot = Snapshot::read(&h.ch, now);
        Unit {
            applier: Applier::new(config.accepted_installer_max_ma()),
            auth: InstallerAuth::from_config(&config),
            config,
            flash: BTreeMap::new(),
            flash_ok: true,
            slots: leak(Slots::new()),
            hub: leak(Hub::new()),
            clients: Vec::new(),
            cmd_chan: VecDeque::new(),
            doorbell: None,
            snapshot,
            fed_events: h.events.len(),
            h,
            header: None,
            flow: None,
            puts: Vec::new(),
            model,
            timeline: vec![(now, model)],
            checked_frames: 0,
            checked_transitions: 0,
            log: Vec::new(),
            restarts: 0,
            tokens: 0,
        }
    }

    fn now(&self) -> u64 {
        self.h.now
    }

    // ---- boot ------------------------------------------------------------------------------

    /// Nova restarts: everything in RAM goes (sessions, lockout, latch, queued commands, the
    /// WebSocket connections, the unsaved settings), the flash stays, the controller and the
    /// clock go on.
    fn reboot(&mut self) {
        self.restarts += 1;
        self.clients.clear();
        self.flow = None;
        self.puts.clear();
        self.cmd_chan.clear();
        self.doorbell = None;
        self.header = None;
        let entries: Vec<(RecordKey, &[u8])> = self
            .flash
            .iter()
            .map(|(k, v)| (RecordKey::from_u8(*k).expect("a key"), v.as_slice()))
            .collect();
        self.config = ConfigManager::load(&entries, [0xa1, 0xb2, 0xc3]);
        self.applier = Applier::new(self.config.accepted_installer_max_ma());
        self.auth = InstallerAuth::from_config(&self.config);
        self.slots = leak(Slots::new());
        self.hub = leak(Hub::new());
        let settings = self.config.boot_settings();
        self.h
            .restart_nova_with(self.config.charger_config(), settings);
        self.fed_events = self.h.events.len();
        self.model = Bounds {
            installer_ma: self.h.ch.config().installer_max_ma,
            permanent_ma: settings.permanent_ma,
            temporary: None,
        };
        self.note();
        self.snapshot = Snapshot::read(&self.h.ch, self.now());
    }

    fn note(&mut self) {
        self.timeline.push((self.now(), self.model));
    }

    // ---- time and the loops -----------------------------------------------------------------

    fn advance(&mut self, ms: u64) {
        let end = self.now() + ms;
        while self.now() < end {
            let step = (end - self.now()).min(TICK_MS);
            self.h.advance(step);
            self.tick();
        }
        self.check_wire();
    }

    /// One turn of every task, in the order a loop of the firmware would take them.
    fn tick(&mut self) {
        self.flash_writer();
        self.core1();
        self.submit_task();
        self.poll_puts();
        self.poll_flow();
        self.poll_ws();
        self.config_owner();
    }

    fn flash_writer(&mut self) {
        for _ in 0..20 {
            let now = self.now();
            match self.config.poll_write(now) {
                Some(Step::Run(op)) => {
                    if self.flash_ok {
                        match &op {
                            FlashOp::Write { key, bytes } => {
                                self.flash.insert(*key as u8, bytes.to_vec());
                            }
                            FlashOp::Erase { key } => {
                                self.flash.remove(&(*key as u8));
                            }
                        }
                    }
                    if let Some(c) = self.config.done(now, op.key(), self.flash_ok) {
                        self.deliver(c);
                    }
                }
                Some(Step::Report(c)) => self.deliver(c),
                None => return,
            }
        }
    }

    /// Every completion of the manager reaches both the PIN writer and the applier.
    fn deliver(&mut self, c: Completion) {
        let now = self.now();
        self.auth.completed(c);
        self.applier.completed(now, &c);
    }

    /// The task that owns the manager: starts the erase once ordered, restarts once it is done.
    fn config_owner(&mut self) {
        if self.slots.erase_ordered() {
            self.config.factory_reset(self.now());
        }
        if self.config.reset_complete() {
            self.reboot();
        }
    }

    fn submit_task(&mut self) {
        if let Some(d) = self.applier.poll_submit(self.now()) {
            // Depth 1: a doorbell that finds the channel full is dropped; it is rung again.
            if self.doorbell.is_none() {
                self.doorbell = Some(d);
            }
        }
    }

    /// Core 1: events to the hub, commands, doorbell, the 500 ms snapshot.
    fn core1(&mut self) {
        while self.fed_events < self.h.events.len() {
            self.hub.push_event(self.h.events[self.fed_events]);
            self.fed_events += 1;
        }
        self.run_commands();
        if let Some(d) = self.doorbell.take() {
            self.run_doorbell(d);
        }
        let now = self.now();
        if now.saturating_sub(self.snapshot.read_at_ms) >= PUBLISH_PERIOD_MS {
            self.snapshot = Snapshot::read(&self.h.ch, now);
            let settings = self.snapshot.state.settings;
            self.config.observe_settings(now, &settings);
        }
    }

    fn run_commands(&mut self) {
        while let Some(q) = self.cmd_chan.pop_front() {
            let now = self.now();
            let h = &mut self.h;
            let mut accepted = false;
            self.slots.run(&q, now, |c| {
                let r = h.command(c);
                accepted = r.is_ok();
                r.map(|settings_rev| Accepted { settings_rev })
            });
            if accepted {
                self.model_command(q.command);
            }
        }
    }

    fn model_command(&mut self, c: Command) {
        match c {
            Command::SetPermanentLimit { limit_ma } => self.model.permanent_ma = limit_ma,
            Command::SetTemporaryLimit {
                limit_ma,
                duration_s,
            } => {
                self.model.temporary = Some((limit_ma, self.now() + u64::from(duration_s) * 1000));
            }
            Command::ClearTemporaryLimit => self.model.temporary = None,
            _ => return,
        }
        self.note();
    }

    fn run_doorbell(&mut self, d: Doorbell) {
        let now = self.now();
        let Unit {
            applier,
            slots,
            h,
            model,
            ..
        } = self;
        let mut applied = None;
        applier.run(d, slots, |s| {
            apply_to_charger(&mut h.ch, now, s);
            // The harness's own ground truth, as the installer suite keeps it.
            h.installer_max_ma = s.max_ma();
            if s.commissioning() {
                h.user_permanent_ma = s.max_ma();
            }
            applied = Some((s.max_ma(), s.commissioning()));
        });
        if let Some((max_ma, commissioning)) = applied {
            model.installer_ma = max_ma;
            if commissioning {
                model.permanent_ma = max_ma;
            }
            self.h.pump();
            self.note();
        }
    }

    // ---- responses --------------------------------------------------------------------------

    fn respond(&mut self, label: &'static str, method: &str, path: &str, ex: Exchange) {
        assert_declared(method, path, &ex);
        let schema = match label {
            "state" => "State",
            "command" => "CommandAccepted",
            "login" => "LoginResult",
            "limits" => "InstallerLimits",
            _ => "Empty",
        };
        let case = if ex.status >= 400 {
            format!(
                "e2e_{label}_{}_{}",
                ex.status,
                between(&ex.body, r#""code":""#, "\"")
            )
        } else if label == "state" {
            format!(
                "e2e_state_{}_{}",
                between(&ex.body, r#""status":{"kind":""#, "\""),
                between(&ex.body, r#""mode":""#, "\"")
            )
        } else {
            format!("e2e_{label}_{}", ex.status)
        };
        sample_once(schema, &case, &ex);
        self.log.push(Logged {
            label,
            status: ex.status,
            body: ex.body,
        });
    }

    fn refuse(&mut self, label: &'static str, method: &str, path: &str, e: ApiError) {
        self.respond(label, method, path, error_exchange(e));
    }

    fn last(&self, label: &str) -> &Logged {
        self.log
            .iter()
            .rev()
            .find(|l| l.label == label)
            .unwrap_or_else(|| panic!("no {label} response"))
    }

    // ---- handlers (network core) ------------------------------------------------------------

    /// A user command route, through the reply slots as the glue does.
    fn command(&mut self, path: &'static str, body: &str) {
        self.command_stalled(path, body, 0);
    }

    /// As [`Self::command`] with core 1 not running for `stall_ms` after the submit (the wait
    /// ends at the deadline, 1000 ms, whatever the stall).
    fn command_stalled(&mut self, path: &'static str, body: &str, stall_ms: u64) {
        let req = request("POST", path, body);
        let call = match dispatch(&POLICY, &req) {
            Ok(call) => call,
            Err(e) => return self.refuse("command", "POST", path, e),
        };
        let cmd = command_of(&call).expect("a command route");
        let now = self.now();
        let outcome = match self.slots.submit(cmd, now) {
            None => Outcome::QueueFull,
            Some((pending, queued)) => {
                if self.cmd_chan.len() >= CMD_CHANNEL {
                    // try_send failed: the Pending is dropped, which frees the slot.
                    drop(pending);
                    Outcome::QueueFull
                } else {
                    self.cmd_chan.push_back(queued);
                    if stall_ms > 0 {
                        self.h.jump(stall_ms);
                    }
                    self.run_commands();
                    pending.finish()
                }
            }
        };
        let ex = exchange(|buf| render_outcome(outcome, buf));
        self.respond("command", "POST", path, ex);
        // A stalled core catches up with the clock.
        self.h.advance(1);
    }

    fn get_state(&mut self) {
        let req = request("GET", "/api/v1/state", "");
        let Ok(Call::GetState) = dispatch(&POLICY, &req) else {
            panic!("not the state route")
        };
        let ctx = self.context();
        let now = self.now();
        let ex = exchange(|buf| render::json(200, &state_doc(&self.snapshot, now, &ctx), buf));
        self.respond("state", "GET", "/api/v1/state", ex);
    }

    fn context(&self) -> StateContext {
        StateContext {
            clock: match self.h.wall_clock {
                Some(_) => ClockStatus::Synced { last_sync_age_s: 0 },
                None => ClockStatus::Unset,
            },
            clock_jumped: false,
            pin_status: self.auth.pin_status(),
            commissioned: self.config.is_commissioned(),
            warnings: self.config.warnings(),
        }
    }

    fn claim(&mut self, pin: &str) {
        const PATH: &str = "/api/v1/auth/pin";
        let body = format!(r#"{{"new_pin":"{pin}"}}"#);
        let header = self.header.clone();
        let req = req_with(header.as_deref(), "POST", PATH, &body);
        let Ok(Call::SetPin(gated)) = dispatch(&POLICY, &req) else {
            panic!("not the PIN route")
        };
        let now = self.now();
        let salt = [7; 16];
        let result = self
            .auth
            .set_pin(gated, req.authorization, now, salt, PIN_ITERATIONS)
            .map(|_| ());
        if let Err(e) = result {
            return self.refuse("pin", "POST", PATH, e);
        }
        for _ in 0..200 {
            match self.auth.poll_pin(self.now(), STEP_ITERATIONS) {
                PinPoll::Stage(c) => {
                    let r = self.config.stage_credentials(c);
                    self.auth.staged(r);
                }
                PinPoll::Done(_, Ok(())) => {
                    let ex = exchange(render_empty);
                    return self.respond("pin", "POST", PATH, ex);
                }
                PinPoll::Done(_, Err(e)) => return self.refuse("pin", "POST", PATH, e),
                PinPoll::Idle | PinPoll::Yield => {}
            }
            self.flash_writer();
        }
        panic!("the PIN write never ended");
    }

    fn login(&mut self, pin: &str) {
        const PATH: &str = "/api/v1/auth/login";
        let body = format!(r#"{{"pin":"{pin}"}}"#);
        let req = request("POST", PATH, &body);
        let call = match dispatch(&POLICY, &req) {
            Ok(Call::Login(g)) => g,
            Ok(_) => panic!("not the login route"),
            Err(e) => return self.refuse("login", "POST", PATH, e),
        };
        let now = self.now();
        let mut login = match self.auth.begin_login(call, now) {
            Ok(l) => l,
            Err(e) => return self.refuse("login", "POST", PATH, e),
        };
        self.tokens = self.tokens.wrapping_add(1);
        let random = [self.tokens; 16];
        loop {
            match self.auth.step_login(login, STEP_ITERATIONS, now, || random) {
                Ok(LoginStep::Pending(next)) => login = next,
                Ok(LoginStep::Session(token)) => {
                    self.header = Some(format!("Bearer {}", token.as_str()).into_bytes());
                    let doc = LoginResult {
                        token: token.as_str(),
                        idle_timeout_s: IDLE_TIMEOUT_S,
                        expires_in_s: ABSOLUTE_TIMEOUT_S,
                    };
                    let ex = exchange(|buf| render::json(200, &doc, buf));
                    return self.respond("login", "POST", PATH, ex);
                }
                Err(e) => return self.refuse("login", "POST", PATH, e),
            }
        }
    }

    fn logout(&mut self) {
        const PATH: &str = "/api/v1/auth/logout";
        let now = self.now();
        let header = self.header.clone();
        match self.auth.logout(header.as_deref(), now) {
            Ok(()) => {
                self.header = None;
                let ex = exchange(render_empty);
                self.respond("logout", "POST", PATH, ex);
            }
            Err(e) => self.refuse("logout", "POST", PATH, e),
        }
    }

    /// `PUT installer/limits`: staged now, answered by [`Self::poll_puts`].
    fn put_limits(&mut self, max_ma: u32) {
        const PATH: &str = "/api/v1/installer/limits";
        let body = format!(r#"{{"max_current_ma":{max_ma}}}"#);
        let header = self.header.clone();
        let req = req_with(header.as_deref(), "PUT", PATH, &body);
        let call = match dispatch(&POLICY, &req) {
            Ok(Call::PutInstallerLimits(g)) => g,
            Ok(_) => panic!("not the limits route"),
            Err(e) => return self.refuse("limits", "PUT", PATH, e),
        };
        let now = self.now();
        let staged = self
            .auth
            .authorize(req.authorization, now)
            .and_then(|authorized| {
                let installer = call.open(&authorized)?;
                self.applier
                    .stage(&mut self.config, self.slots, now, installer)
            });
        match staged {
            Ok(ticket) => self.puts.push(PutWait { ticket }),
            Err(e) => self.refuse("limits", "PUT", PATH, e),
        }
        self.flash_writer();
    }

    fn poll_puts(&mut self) {
        let now = self.now();
        let mut waiting = Vec::new();
        for put in std::mem::take(&mut self.puts) {
            match self.applier.poll_put(put.ticket, now) {
                PutPoll::Pending => waiting.push(put),
                PutPoll::Done(result) => {
                    let ex = exchange(|buf| render_put_limits(result, buf));
                    self.respond("limits", "PUT", "/api/v1/installer/limits", ex);
                }
            }
        }
        self.puts = waiting;
    }

    fn get_limits(&mut self) {
        const PATH: &str = "/api/v1/installer/limits";
        let header = self.header.clone();
        let req = req_with(header.as_deref(), "GET", PATH, "");
        let call = match dispatch(&POLICY, &req) {
            Ok(Call::GetInstallerLimits(g)) => g,
            Ok(_) => panic!("not the limits route"),
            Err(e) => return self.refuse("limits", "GET", PATH, e),
        };
        let now = self.now();
        match self
            .auth
            .authorize(req.authorization, now)
            .and_then(|authorized| call.open(&authorized))
        {
            Ok(()) => {
                let view = self.applier.view(&self.config);
                let ex = exchange(|buf| render_limits(view, buf));
                self.respond("limits", "GET", PATH, ex);
            }
            Err(e) => self.refuse("limits", "GET", PATH, e),
        }
    }

    fn factory_reset(&mut self, pin: &str) {
        const PATH: &str = "/api/v1/installer/factory-reset";
        let body = format!(r#"{{"confirm":"factory-reset","current_pin":"{pin}"}}"#);
        let header = self.header.clone();
        let req = req_with(header.as_deref(), "POST", PATH, &body);
        let call = match dispatch(&POLICY, &req) {
            Ok(Call::FactoryReset(g)) => g,
            Ok(_) => panic!("not the reset route"),
            Err(e) => return self.refuse("reset", "POST", PATH, e),
        };
        let now = self.now();
        match ResetFlow::begin(&mut self.auth, call, req.authorization, now, self.slots) {
            // One flow at a time: a second one is refused by `begin` (503 busy) while latched.
            Ok(flow) => self.flow = Some(flow),
            Err(e) => self.refuse("reset", "POST", PATH, e),
        }
    }

    /// The reset handler's task: polled every tick, so at every new snapshot.
    fn poll_flow(&mut self) {
        const PATH: &str = "/api/v1/installer/factory-reset";
        let Some(mut flow) = self.flow.take() else {
            return;
        };
        let now = self.now();
        match flow.step(&mut self.auth, &self.snapshot, now, STEP_ITERATIONS) {
            Ok(Progress::Yield) => self.flow = Some(flow),
            Ok(Progress::Send(queued)) => {
                if self.cmd_chan.len() >= CMD_CHANNEL {
                    let e = flow.queue_full();
                    self.refuse("reset", "POST", PATH, e);
                } else {
                    self.cmd_chan.push_back(queued);
                    self.flow = Some(flow);
                }
            }
            Ok(Progress::Accepted(order)) => {
                let ex = exchange(reset::render_accepted);
                self.respond("reset", "POST", PATH, ex);
                // The 202 is written; dropping the order orders the erase.
                drop(order);
            }
            Err(e) => self.refuse("reset", "POST", PATH, e),
        }
    }

    fn restart(&mut self) {
        const PATH: &str = "/api/v1/installer/restart";
        let header = self.header.clone();
        let req = req_with(header.as_deref(), "POST", PATH, "{}");
        let call = match dispatch(&POLICY, &req) {
            Ok(Call::Restart(g)) => g,
            Ok(_) => panic!("not the restart route"),
            Err(e) => return self.refuse("restart", "POST", PATH, e),
        };
        let now = self.now();
        match reset::restart(&mut self.auth, call, req.authorization, now, self.slots) {
            Ok(_restart) => {
                let ex = exchange(reset::render_accepted);
                self.respond("restart", "POST", PATH, ex);
                self.reboot();
            }
            Err(e) => self.refuse("restart", "POST", PATH, e),
        }
    }

    fn ws_connect(&mut self) {
        let mut req = request("GET", "/api/v1/events", "");
        req.websocket_upgrade = true;
        let Ok(Call::Events) = dispatch(&POLICY, &req) else {
            panic!("not the events route")
        };
        match self.hub.admit() {
            Ok(client) => self.clients.push(Ws {
                client,
                last_event_seq: None,
                frames: Vec::new(),
            }),
            Err(e) => self.refuse("ws", "GET", "/api/v1/events", e),
        }
    }

    fn ws_drop(&mut self) {
        self.clients.pop();
    }

    fn poll_ws(&mut self) {
        let ctx = self.context();
        let now = self.now();
        let snapshot = self.snapshot;
        let mut seen = Vec::new();
        for ws in &mut self.clients {
            let mut buf = [0u8; api::ws::FRAME_BUF];
            while let Some(n) = ws
                .client
                .poll(now, &snapshot, &ctx, &mut buf)
                .expect("a frame fits its buffer")
            {
                let frame = String::from_utf8(buf[..n].to_vec()).expect("JSON is UTF-8");
                if frame.starts_with(r#"{"type":"event","seq":"#) {
                    let seq: u32 = between(&frame, r#""seq":"#, ",").parse().expect("seq");
                    assert!(
                        ws.last_event_seq.is_none_or(|last| seq > last),
                        "events out of order: {seq} after {:?}",
                        ws.last_event_seq
                    );
                    ws.last_event_seq = Some(seq);
                } else {
                    assert!(frame.starts_with(r#"{"type":"state","seq":"#), "{frame}");
                }
                seen.push(frame.clone());
                ws.frames.push(frame);
            }
        }
        for frame in seen {
            let (schema, case) = if frame.starts_with(r#"{"type":"event""#) {
                (
                    "WsEvent",
                    between(&frame, r#""event":{"kind":""#, "\"").to_owned(),
                )
            } else {
                (
                    "WsState",
                    format!("e2e_{}", between(&frame, r#""status":{"kind":""#, "\"")),
                )
            };
            let ex = Exchange {
                status: 200,
                retry_after_s: None,
                body: frame,
            };
            sample_once(schema, &format!("e2e_{case}"), &ex);
        }
    }

    // ---- oracles ----------------------------------------------------------------------------

    /// The two global oracles over the frames and transitions not checked yet.
    fn check_wire(&mut self) {
        let cable_ma = u32::from(self.h.ctl.max_a()) * 1000;
        for i in self.checked_frames..self.h.sent.len() {
            let s = &self.h.sent[i];
            let Some(rest) = s.body.strip_prefix("SC ") else {
                continue;
            };
            let n: u32 = rest
                .split(' ')
                .next()
                .and_then(|n| n.parse().ok())
                .expect("a current");
            // Entries of this millisecond and the one before it: an operation of the same
            // millisecond may have changed the bound just after this frame left.
            let before = self.timeline.iter().rposition(|(t, _)| *t < s.at_ms);
            let permitted = self
                .timeline
                .iter()
                .enumerate()
                .filter(|(j, (t, _))| *t == s.at_ms || Some(*j) == before)
                .map(|(_, (_, b))| b.permitted_ma(s.at_ms, cable_ma))
                .max()
                .unwrap_or(0);
            if permitted < MIN_LIMIT_MA {
                // Only the 6 A comms-loss re-send is allowed (charge-control D12).
                assert_eq!(
                    n, 6,
                    "{} at {} with {permitted} mA permitted",
                    s.body, s.at_ms
                );
            } else {
                assert!(
                    n * 1000 <= permitted,
                    "{} at {} above the permitted {permitted} mA",
                    s.body,
                    s.at_ms
                );
            }
        }
        self.checked_frames = self.h.sent.len();
        let transitions = &self.h.ctl.transitions;
        for j in self.checked_transitions..transitions.len() {
            let wake = &transitions[j];
            let closes =
                wake.cause == Cause::Nova && wake.from == 0xFE && matches!(wake.to, 0x01..=0x03);
            if !closes {
                continue;
            }
            let opened = transitions[..j].iter().rposition(|t| {
                t.cause == Cause::Nova && t.to == 0xFE && matches!(t.from, 0x01..=0x03)
            });
            if let Some(open) = opened {
                let rebooted = transitions[open..j].iter().any(|t| t.cause == Cause::Boot);
                assert!(
                    rebooted || wake.at_ms - transitions[open].at_ms >= MIN_OFF_MS,
                    "relay closed at {} after `$FS` at {}",
                    wake.at_ms,
                    transitions[open].at_ms
                );
            }
        }
        self.checked_transitions = transitions.len();
    }

    /// Invariants that hold between operations.
    fn check_state(&self) {
        // The applier's value and the charger's maximum agree once nothing is pending.
        if !self.applier.apply_pending() {
            assert_eq!(
                self.h.ch.config().installer_max_ma,
                self.applier.accepted_max_ma()
            );
        }
        // A reset that holds the latch past the pause has Off in force.
        if self.slots.erase_ordered() {
            assert!(self.h.mode_off, "erase ordered with the charger not Off");
        }
        for ws in &self.clients {
            assert!(ws
                .frames
                .first()
                .is_none_or(|f| f.starts_with(r#"{"type":"state""#)));
        }
    }

    fn count_from(&self, from: usize, body: &str) -> usize {
        self.h.count(from, body)
    }
}

fn req_with<'a>(
    authorization: Option<&'a [u8]>,
    method: &'a str,
    path: &'a str,
    body: &'a str,
) -> Request<'a> {
    Request {
        authorization,
        ..request(method, path, body)
    }
}

fn render_empty(buf: &mut [u8]) -> Result<render::Reply, render::BufferFull> {
    render::json(200, &EmptyDoc {}, buf)
}

// ---- the walkthrough ------------------------------------------------------------------------

const MODE: &str = "/api/v1/commands/mode";
const PERMANENT: &str = "/api/v1/commands/permanent-limit";
const TEMPORARY: &str = "/api/v1/commands/temporary-limit";
const CLEAR: &str = "/api/v1/commands/clear-temporary-limit";
const PAUSE: &str = "/api/v1/commands/pause";
const RESUME: &str = "/api/v1/commands/resume";

#[test]
fn scenario_claim_login_commission_limit_flood_off_reset_restart() {
    let mut u = Unit::fresh();
    u.ws_connect();
    u.advance(5000);

    // Fresh unit: unclaimed, not commissioned, the installer gate closed (a `$FS` was sent).
    u.get_state();
    let state = u.last("state").body.clone();
    assert!(state.contains(r#""pin_status":"unclaimed""#), "{state}");
    assert!(state.contains(r#""commissioned":false"#), "{state}");
    assert!(state.contains("installer_config_invalid"), "{state}");
    assert!(
        u.count_from(0, "FS") >= 1,
        "a closed gate pauses the controller"
    );

    // Claim, then a second claim without a session is refused.
    u.claim(PIN);
    assert_eq!(u.last("pin").status, 200);
    u.claim("111111");
    assert_eq!(u.last("pin").status, 401);
    u.login("000000");
    assert_eq!(u.last("login").status, 401);
    u.login(PIN);
    assert_eq!(u.last("login").status, 200);
    assert!(u.header.is_some());

    // Commission: the maximum and the user limit become 24000 mA once the charger ran it.
    u.put_limits(24_000);
    u.advance(2000);
    assert_eq!(u.last("limits").status, 200, "{:?}", u.last("limits"));
    assert_eq!(
        u.last("limits").body,
        r#"{"max_current_ma":24000,"saved":true,"apply_pending":false}"#
    );
    assert_eq!(u.h.ch.config().installer_max_ma, 24_000);
    assert_eq!(u.h.ch.settings().permanent_ma, 24_000);
    u.get_limits();
    assert_eq!(u.last("limits").status, 200);
    // The vehicle charges again only after the 60 s dwell from the `$FS`.
    u.advance(70_000);
    u.get_state();
    assert!(u
        .last("state")
        .body
        .contains(r#""status":{"kind":"charging""#));
    assert!(u.h.ctl.capacity_a <= 24);

    // User limits: lower, refused above the installer maximum, temporary needs a clock.
    u.command(PERMANENT, r#"{"limit_ma":10000}"#);
    assert_eq!(u.last("command").status, 200);
    u.advance(3000);
    assert_eq!(u.h.ctl.capacity_a, 10);
    u.command(PERMANENT, r#"{"limit_ma":30000}"#);
    assert_eq!(u.last("command").status, 422, "{:?}", u.last("command"));
    u.command(TEMPORARY, r#"{"limit_ma":8000,"duration_s":120}"#);
    assert_eq!(u.last("command").status, 409, "no clock yet");
    u.h.set_wall_clock(1_800_000_000);
    u.command(TEMPORARY, r#"{"limit_ma":8000,"duration_s":120}"#);
    assert_eq!(u.last("command").status, 200, "{:?}", u.last("command"));
    u.advance(3000);
    assert_eq!(u.h.ctl.capacity_a, 8);
    u.command(CLEAR, "{}");
    assert_eq!(u.last("command").status, 200);
    u.advance(3000);
    assert_eq!(u.h.ctl.capacity_a, 10);

    // Pause/resume flood at 10 Hz: one `$FS`, no `$FE` before the 60 s dwell.
    let from = u.h.sent.len();
    for i in 0..100 {
        u.command(if i % 2 == 0 { PAUSE } else { RESUME }, "{}");
        u.advance(100);
    }
    assert!(u.count_from(from, "FS") <= 1, "{:?}", u.h.bodies_from(from));
    assert!(u.count_from(from, "FE") <= 1, "{:?}", u.h.bodies_from(from));

    // Mode Off: paused for good, nothing wakes it.
    u.command(MODE, r#"{"mode":"off"}"#);
    assert_eq!(u.last("command").status, 200);
    u.advance(70_000);
    let from = u.h.sent.len();
    u.command(RESUME, "{}");
    assert_eq!(u.last("command").status, 409, "{:?}", u.last("command"));
    u.advance(70_000);
    assert_eq!(u.count_from(from, "FE"), 0);

    // Factory reset: a wrong PIN counts and changes nothing, the right one erases and restarts.
    u.factory_reset("000000");
    u.advance(300);
    assert_eq!(u.last("reset").status, 401);
    assert!(!u.slots.is_latched());
    u.factory_reset(PIN);
    // Under the latch a user command is refused (503 busy) and nothing is applied.
    u.advance(300);
    u.command(PERMANENT, r#"{"limit_ma":7000}"#);
    assert_eq!(u.last("command").status, 503, "{:?}", u.last("command"));
    u.advance(15_000);
    assert_eq!(u.last("reset").status, 202, "{:?}", u.last("reset"));
    assert_eq!(u.restarts, 1);
    assert!(
        u.flash.is_empty(),
        "every record erased: {:?}",
        u.flash.keys()
    );
    assert_eq!(u.config.pin_status(), config::PinStatus::Unclaimed);
    assert!(!u.config.is_commissioned());
    assert!(u.clients.is_empty(), "the connection went with the restart");

    // After the restart: a fresh unit again, still paused, claimable again.
    let from = u.h.sent.len();
    u.advance(70_000);
    u.get_state();
    let state = u.last("state").body.clone();
    assert!(state.contains(r#""pin_status":"unclaimed""#), "{state}");
    assert_eq!(
        u.count_from(from, "FE"),
        0,
        "nothing wakes an uncommissioned unit"
    );
    u.ws_connect();
    u.advance(1000);
    assert!(u.clients[0].frames[0].starts_with(r#"{"type":"state""#));
    u.claim(PIN);
    assert_eq!(u.last("pin").status, 200);
    u.check_state();
}

// ---- the random interleavings ----------------------------------------------------------------

#[derive(Clone, Debug)]
enum Step_ {
    Advance(u64),
    Claim,
    Login(bool),
    Logout,
    Commission(u32),
    GetLimits,
    Mode(bool),
    Pause,
    Resume,
    Limit(u32),
    Temporary(u32, u32),
    ClearTemporary,
    Flood(u8),
    Clock,
    Reset(bool),
    Restart,
    Mute(bool),
    LocalSleep,
    LocalWake,
    WsConnect,
    WsDrop,
    GetState,
    Stalled(u64),
    FlashOk(bool),
}

fn step() -> impl Strategy<Value = Step_> {
    prop_oneof![
        8 => (1u64..20_000).prop_map(Step_::Advance),
        3 => (60_000u64..130_000).prop_map(Step_::Advance),
        2 => Just(Step_::Claim),
        3 => any::<bool>().prop_map(Step_::Login),
        1 => Just(Step_::Logout),
        3 => prop_oneof![Just(0u32), 5000u32..90_000, Just(32_000), Just(16_000)]
            .prop_map(Step_::Commission),
        1 => Just(Step_::GetLimits),
        2 => any::<bool>().prop_map(Step_::Mode),
        2 => Just(Step_::Pause),
        2 => Just(Step_::Resume),
        3 => (0u32..40_000).prop_map(Step_::Limit),
        2 => (0u32..40_000, 0u32..4000).prop_map(|(l, d)| Step_::Temporary(l, d)),
        1 => Just(Step_::ClearTemporary),
        2 => (2u8..40).prop_map(Step_::Flood),
        1 => Just(Step_::Clock),
        2 => any::<bool>().prop_map(Step_::Reset),
        1 => Just(Step_::Restart),
        1 => any::<bool>().prop_map(Step_::Mute),
        1 => Just(Step_::LocalSleep),
        1 => Just(Step_::LocalWake),
        2 => Just(Step_::WsConnect),
        1 => Just(Step_::WsDrop),
        1 => Just(Step_::GetState),
        1 => (1001u64..3000).prop_map(Step_::Stalled),
        1 => any::<bool>().prop_map(Step_::FlashOk),
    ]
}

fn run(u: &mut Unit, s: Step_) {
    match s {
        Step_::Advance(ms) => u.advance(ms),
        Step_::Claim => u.claim(PIN),
        Step_::Login(good) => u.login(if good { PIN } else { "000000" }),
        Step_::Logout => u.logout(),
        Step_::Commission(ma) => u.put_limits(ma),
        Step_::GetLimits => u.get_limits(),
        Step_::Mode(off) => u.command(
            MODE,
            if off {
                r#"{"mode":"off"}"#
            } else {
                r#"{"mode":"normal"}"#
            },
        ),
        Step_::Pause => u.command(PAUSE, "{}"),
        Step_::Resume => u.command(RESUME, "{}"),
        Step_::Limit(ma) => u.command(PERMANENT, &format!(r#"{{"limit_ma":{ma}}}"#)),
        Step_::Temporary(ma, s) => u.command(
            TEMPORARY,
            &format!(r#"{{"limit_ma":{ma},"duration_s":{}}}"#, s.max(60)),
        ),
        Step_::ClearTemporary => u.command(CLEAR, "{}"),
        Step_::Flood(n) => {
            for i in 0..n {
                u.command(if i % 2 == 0 { PAUSE } else { RESUME }, "{}");
                u.advance(100);
            }
        }
        Step_::Clock => {
            let t = 1_800_000_000 + u.now() / 1000;
            u.h.set_wall_clock(t);
        }
        Step_::Reset(good) => u.factory_reset(if good { PIN } else { "000000" }),
        Step_::Restart => u.restart(),
        Step_::Mute(m) => u.h.ctl.mute = m,
        Step_::LocalSleep => {
            if !u.h.ctl.mute && !u.h.ctl.boot_locked && matches!(u.h.ctl.state, 1..=3) {
                let at = u.h.ctl.sleep_by_itself(u.now(), Cause::Button);
                u.h.inject(&at);
            }
        }
        Step_::LocalWake => {
            if !u.h.ctl.mute && !u.h.ctl.boot_locked && u.h.ctl.state == 0xFE {
                let at = u.h.ctl.wake_by_itself(u.now());
                u.h.inject(&at);
            }
        }
        Step_::WsConnect => u.ws_connect(),
        Step_::WsDrop => u.ws_drop(),
        Step_::GetState => u.get_state(),
        Step_::Stalled(ms) => {
            let rev = u.h.ch.state(u.now()).settings_rev;
            u.command_stalled(PAUSE, "{}", ms);
            let last = u.last("command");
            if last.status == 504 {
                assert_eq!(
                    u.h.ch.state(u.now()).settings_rev,
                    rev,
                    "a 504 command changed the settings"
                );
            }
        }
        Step_::FlashOk(ok) => u.flash_ok = ok,
    }
}

/// What the random cases exercised, summed over all of them (checked against minimums, so the
/// oracles are known to have seen the interesting paths).
#[derive(Default)]
struct Coverage {
    cases: usize,
    claimed: usize,
    commissioned: usize,
    sc_frames: usize,
    fs_frames: usize,
    fe_frames: usize,
    temporary: usize,
    gateway_504: usize,
    busy_503: usize,
    reset_accepted: usize,
    restarts: usize,
    ws_events: usize,
    resync_or_full: usize,
}

impl Coverage {
    fn add(&mut self, u: &Unit) {
        let n = |f: &dyn Fn(&Logged) -> bool| usize::from(u.log.iter().any(f));
        self.cases += 1;
        self.claimed +=
            usize::from(u.config.pin_status() == config::PinStatus::Claimed || u.restarts > 0);
        self.commissioned += usize::from(u.timeline.iter().any(|(_, b)| b.installer_ma > 0));
        self.sc_frames += usize::from(u.h.sent.iter().any(|s| s.body.starts_with("SC ")));
        self.fs_frames += usize::from(u.count_from(0, "FS") > 0);
        self.fe_frames += usize::from(u.count_from(0, "FE") > 0);
        self.temporary += usize::from(u.timeline.iter().any(|(_, b)| b.temporary.is_some()));
        self.gateway_504 += n(&|l| l.label == "command" && l.status == 504);
        self.busy_503 += n(&|l| l.status == 503);
        self.reset_accepted += n(&|l| l.label == "reset" && l.status == 202);
        self.restarts += usize::from(u.restarts > 0);
        self.ws_events += usize::from(u.clients.iter().any(|w| w.last_event_seq.is_some()));
        self.resync_or_full += n(&|l| l.label == "ws");
    }
}

#[test]
fn no_sequence_exceeds_the_permitted_current_or_closes_the_relay_early() {
    use proptest::test_runner::{Config, TestRunner};
    let coverage = std::cell::RefCell::new(Coverage::default());
    let mut runner = TestRunner::new(Config {
        cases: 400,
        ..Config::default()
    });
    runner
        .run(
            &(0u8..4, prop::collection::vec(step(), 1..40)),
            |(setup, steps)| {
                let mut u = Unit::fresh();
                u.advance(1000);
                // How far the unit got before the random part: a fresh unit, claimed and logged in,
                // commissioned, commissioned with a clock and the vehicle charging.
                if setup >= 1 {
                    u.claim(PIN);
                    u.login(PIN);
                }
                if setup >= 2 {
                    u.put_limits(24_000);
                    u.advance(2000);
                }
                if setup >= 3 {
                    u.h.set_wall_clock(1_800_000_000);
                    u.advance(70_000);
                }
                for s in steps {
                    run(&mut u, s);
                    u.check_wire();
                    u.check_state();
                }
                // The line is restored, the flash works and everything settles.
                u.h.ctl.mute = false;
                u.flash_ok = true;
                u.advance(130_000);
                u.check_state();
                coverage.borrow_mut().add(&u);
                Ok(())
            },
        )
        .unwrap();
    let c = coverage.into_inner();
    eprintln!(
        "cases {} claimed {} commissioned {} sc {} fs {} fe {} temporary {} 504 {} 503 {} \
         reset 202 {} restarts {} ws events {} too-many-clients {}",
        c.cases,
        c.claimed,
        c.commissioned,
        c.sc_frames,
        c.fs_frames,
        c.fe_frames,
        c.temporary,
        c.gateway_504,
        c.busy_503,
        c.reset_accepted,
        c.restarts,
        c.ws_events,
        c.resync_or_full
    );
    assert!(c.claimed >= 20, "claims");
    assert!(c.commissioned >= 10, "commissionings");
    assert!(c.sc_frames >= 10, "`$SC` frames");
    assert!(c.fs_frames >= 20, "`$FS` frames");
    assert!(c.fe_frames >= 3, "`$FE` frames");
    assert!(c.temporary >= 3, "temporary limits");
    assert!(c.gateway_504 >= 1, "stalled core");
    assert!(c.reset_accepted >= 1, "factory resets");
    assert!(c.restarts >= 3, "restarts");
    assert!(c.ws_events >= 5, "WebSocket events");
}
