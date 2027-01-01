//! Task 7.1: the API end to end, L1. Fake controller -> real `Charger` -> the API pure functions,
//! played through [`Unit`], the first executable model of the firmware glue: one `Slots` shared by
//! the "network core" (handlers) and "core 1" (charger loop), `Pending::finish`, a snapshot read
//! on core 1 and served with `state_doc`, the installer `Applier` with its depth-1 doorbell, the
//! `ResetFlow` and the `Slots` latch, the WebSocket `Hub`/`Client`, and a `ConfigManager` over a
//! map standing in for flash. The glue obligations are those of the follow-up lines at the end
//! of `openspec/changes/m1-api-v1/tasks.md`.
//!
//! Global oracles, checked after every operation on every frame the fake controller received:
//! - (a) no `$SC` above the permitted current when it was sent: the minimum of the installer
//!   maximum, the user (permanent or running temporary) limit and the cable/controller maximum.
//!   The installer term is `ConfigManager::accepted_installer_max_ma()` at each installer
//!   completion, never what the applier ran; a decrease may take [`APPLY_LAG_MS`] to reach the
//!   charger, and every tick asserts that the charger runs at most the accepted value (after
//!   that lag) and, under a factory-reset latch, at most what it ran when the latch was taken.
//!   The user terms come from the commands the API accepted. The timeline is keyed by frame
//!   index, so a command's own frames are held to its new value;
//! - (b) no relay closure by Nova within `MIN_OFF_MS` (30000 ms) of the `$FS` that opened the relay or of a Nova
//!   start (charge-control D11, kept across controller reboots), from the fake controller's
//!   record of who changed its state; no `$FE` or `$SB` at all while the reset latch is held.
//!
//! After the final settle: nothing pending in the applier, the charger runs the accepted
//! maximum, an active controller runs at most the permitted current, and mode Off is accepted.
//!
//! The harness of `evse-core` checks its own, stricter per-frame oracles too (it panics on a
//! violation). Every body rendered here goes through `assert_declared` and, once per kind, is
//! written as a sample for `api/check.sh`.
#[path = "../../evse-core/tests/charger_support/mod.rs"]
mod charger_support;
#[allow(dead_code)]
#[path = "handlers/contract_doc.rs"]
mod contract_doc;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;
#[allow(dead_code)]
#[path = "handlers/samples.rs"]
mod samples;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::Mutex;

use api::command::{render_outcome, Outcome};
use api::error::ApiError;
use api::installer::{
    apply_to_charger, render_limits, render_put_limits, Applier, Doorbell, PutPoll, RESUBMIT_MS,
};
use api::installer_auth::{InstallerAuth, LoginStep, PinPoll};
use api::pin::STEP_ITERATIONS;
use api::queue::{Pending, QueuedCommand, Slots, SLOTS};
use api::render::{self, EmptyDoc, LoginResult};
use api::reset::{self, Progress, ResetFlow};
use api::route::{dispatch, Call, InstallerCall, Request};
use api::session::{ABSOLUTE_TIMEOUT_S, IDLE_TIMEOUT_S};
use api::state::{
    info_doc, state_doc, FlashErases, NetworkView, SettingsView, Snapshot, StateContext,
    PUBLISH_PERIOD_MS,
};
use api::ws::{Client, Hub, Interface, MAX_CLIENTS};
use config::clock::ClockStatus;
use config::{
    Completion, ConfigManager, InstallerTicket, Op as FlashOp, OpResult, Pages, RecordKey, Step,
};
use evse_core::charger::{Accepted, ChargeStatus, Command, MIN_LIMIT_MA, MIN_OFF_MS};
use link_support::{Cause, FakeController};
use proptest::prelude::*;

use charger_support::ChargerHarness;
use contract_doc::assert_declared;
use samples::{error_exchange, exchange, request, sample, Exchange, POLICY};

const PIN: &str = "482916";
/// What `info` shows of the settings of this unit.
const SETTINGS: SettingsView = SettingsView {
    hostname: "nova-a1b2c3",
    open_pages: Pages::DEFAULT,
    phases: None,
};
/// PBKDF2 iterations of a new PIN record: few, the test hashes dozens of PINs.
const PIN_ITERATIONS: u32 = 1000;
/// The channel from the network core to core 1 (design D4): a full one is 503 `busy`.
const CMD_CHANNEL: usize = 2;
/// The firmware's loop period on core 1.
const TICK_MS: u64 = 100;
/// How long an accepted installer decrease may take to reach the charger (design D3, "Bound":
/// within `RESUBMIT_MS` plus one loop turn of its verdict). Normally one loop turn; the
/// `RESUBMIT_MS` is for the case where `Applier::run` returned early under the factory-reset
/// latch for a held increase without clearing `rung_at_ms`, so a later decrease is rung only
/// after `RESUBMIT_MS` (or a doorbell was dropped).
const APPLY_LAG_MS: u64 = RESUBMIT_MS + TICK_MS;

/// What the API has let through, as numbers: oracle (a) reads nothing else.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    /// `ConfigManager::accepted_installer_max_ma()` as of the last installer completion.
    installer_ma: u32,
    /// The value before a decrease and when it stops being allowed to run.
    installer_prev: Option<(u32, u64)>,
    permanent_ma: u32,
    /// Accepted temporary limit and the time (ms) it ends.
    temporary: Option<(u32, u64)>,
}

impl Bounds {
    fn installer_ma_at(&self, t_ms: u64) -> u32 {
        match self.installer_prev {
            Some((prev, until_ms)) if t_ms < until_ms => self.installer_ma.max(prev),
            _ => self.installer_ma,
        }
    }

    /// The highest `$SC` allowed at `t_ms`.
    fn permitted_ma(&self, t_ms: u64, cable_ma: u32) -> u32 {
        let user = match self.temporary {
            Some((limit, until)) if t_ms < until => limit,
            _ => self.permanent_ma,
        }
        .max(MIN_LIMIT_MA);
        self.installer_ma_at(t_ms).min(user).min(cable_ma)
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

/// Taken when the reset latch is first seen: what the charger ran, and where its frames start.
#[derive(Clone, Copy)]
struct LatchWatch {
    from_frame: usize,
    installer_max_ma: u32,
}

/// Paths of the model the random cases reached (summed, checked against minimums).
#[derive(Default, Clone, Copy)]
struct Reached {
    temporary_expired_charging: bool,
    decrease_charging: bool,
    decrease_latched: bool,
    queue_full: bool,
    reset_charging: bool,
    stalled: bool,
    abandoned: bool,
    flow_dropped: bool,
}

/// What `load` builds from the flash: everything that lives in RAM and is derived from it.
struct Loaded {
    config: ConfigManager,
    applier: Applier,
    auth: InstallerAuth,
}

fn load(flash: &BTreeMap<u8, Vec<u8>>) -> Loaded {
    let entries: Vec<(RecordKey, &[u8])> = flash
        .iter()
        .map(|(k, v)| (RecordKey::from_u8(*k).expect("a key"), v.as_slice()))
        .collect();
    let config = ConfigManager::load(&entries, [0xa1, 0xb2, 0xc3]);
    Loaded {
        applier: Applier::new(
            config.accepted_installer_max_ma(),
            config.installer_phases(),
        ),
        auth: InstallerAuth::from_config(&config),
        config,
    }
}

/// The firmware around the API: see the module documentation.
struct Unit {
    h: ChargerHarness,
    config: ConfigManager,
    flash: BTreeMap<u8, Vec<u8>>,
    flash_ok: bool,
    /// Turns of the flash writer that find the flash busy: a staged write completes later.
    flash_stall_ticks: u32,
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
    /// The bound in force from this frame index on.
    timeline: Vec<(usize, Bounds)>,
    /// Nova start times: the first is the start of the unit.
    starts: Vec<u64>,
    latch_watch: Option<LatchWatch>,
    checked_frames: usize,
    checked_transitions: usize,
    // observations
    log: Vec<Logged>,
    restarts: u32,
    tokens: u8,
    reached: Reached,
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
        let flash = BTreeMap::new();
        let Loaded {
            config,
            applier,
            auth,
        } = load(&flash);
        let mut h = ChargerHarness::new(config.charger_config(), config.boot_settings(), ctl);
        h.start();
        let model = Bounds {
            installer_ma: h.ch.config().installer_max_ma,
            installer_prev: None,
            permanent_ma: h.ch.settings().permanent_ma,
            temporary: None,
        };
        let now = h.now;
        let snapshot = Snapshot::read(&h.ch, now);
        Unit {
            applier,
            auth,
            config,
            flash,
            flash_ok: true,
            flash_stall_ticks: 0,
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
            timeline: vec![(0, model)],
            starts: vec![now],
            latch_watch: None,
            checked_frames: 0,
            checked_transitions: 0,
            log: Vec::new(),
            restarts: 0,
            tokens: 0,
            reached: Reached::default(),
        }
    }

    fn now(&self) -> u64 {
        self.h.now
    }

    fn charging(&self) -> bool {
        self.h.status() == ChargeStatus::Charging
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
        let Loaded {
            config,
            applier,
            auth,
        } = load(&self.flash);
        self.config = config;
        self.applier = applier;
        self.auth = auth;
        self.slots = leak(Slots::new());
        self.hub = leak(Hub::new());
        let cfg = self.config.charger_config();
        let settings = self.config.boot_settings();
        self.model = Bounds {
            installer_ma: cfg.installer_max_ma,
            installer_prev: None,
            permanent_ma: settings.permanent_ma,
            temporary: None,
        };
        // The frames of the start belong to the new run's bounds.
        self.note_at(self.h.sent.len());
        self.starts.push(self.now());
        self.h.restart_nova_with(cfg, settings);
        self.fed_events = self.h.events.len();
        self.snapshot = Snapshot::read(&self.h.ch, self.now());
    }

    /// The bounds hold from frame index `frame` on.
    fn note_at(&mut self, frame: usize) {
        self.timeline.push((frame, self.model));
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
        if self.flash_stall_ticks > 0 {
            self.flash_stall_ticks -= 1;
        } else {
            self.flash_writer();
        }
        self.core1();
        self.submit_task();
        self.poll_puts();
        self.poll_flow();
        self.poll_ws();
        self.config_owner();
        self.check_tick();
    }

    fn flash_writer(&mut self) {
        for _ in 0..20 {
            let now = self.now();
            match self.config.poll_write(now) {
                Some(Step::History(op)) => panic!("no history here: {op:?}"),
                Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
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
                    if let Some(c) =
                        self.config
                            .done(now, op.key(), OpResult::unlatched(self.flash_ok))
                    {
                        self.deliver(c);
                    }
                }
                Some(Step::Report(c)) => self.deliver(c),
                None => return,
            }
        }
    }

    /// Every completion of the manager reaches both the PIN writer and the applier. An installer
    /// verdict moves the installer term of the oracle to what the manager accepted.
    fn deliver(&mut self, c: Completion) {
        let now = self.now();
        self.auth.completed(c);
        self.applier.completed(now, &c);
        if !matches!(
            c,
            Completion::InstallerStored { .. } | Completion::InstallerUnsaved { .. }
        ) {
            return;
        }
        let accepted = self.config.accepted_installer_max_ma();
        let before = self.model.installer_ma;
        if accepted == before {
            return;
        }
        if accepted < before {
            self.reached.decrease_charging |= self.charging();
            self.reached.decrease_latched |= self.slots.is_latched();
        }
        // The charger may still run a higher value from an earlier decrease that was not
        // applied yet (the apply clears it): an increase back does not end that allowance.
        let running = self.model.installer_ma_at(now);
        self.model.installer_prev = if accepted < before {
            Some((running, now + APPLY_LAG_MS))
        } else {
            self.model.installer_prev.filter(|(_, until)| now < *until)
        };
        self.model.installer_ma = accepted;
        self.note_at(self.h.sent.len());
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
            let start_given = self.h.ch.start_given();
            self.config.observe_user(now, &settings, None, start_given);
        }
    }

    fn run_commands(&mut self) {
        while let Some(q) = self.cmd_chan.pop_front() {
            let now = self.now();
            // The frames the command itself sends are held to its new value.
            let first_frame = self.h.sent.len();
            let h = &mut self.h;
            let mut accepted = false;
            self.slots.run(&q, now, |c| {
                let r = h.command(c);
                accepted = r.is_ok();
                r.map(|settings_rev| Accepted { settings_rev })
            });
            if accepted {
                self.model_command(q.command, first_frame);
            }
        }
    }

    fn model_command(&mut self, c: Command, first_frame: usize) {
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
        self.note_at(first_frame);
    }

    fn run_doorbell(&mut self, d: Doorbell) {
        let now = self.now();
        let first_frame = self.h.sent.len();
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
            // The charger now runs the accepted value: no earlier, higher one is left over.
            model.installer_prev = None;
            if commissioning {
                model.permanent_ma = max_ma;
            }
            self.note_at(first_frame);
            self.h.pump();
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

    /// A user command route up to its queueing: the guard, the router, a slot and a place in
    /// the channel. `None` when it was refused or could not be queued (503 `busy`, already
    /// answered, nothing applied).
    fn submit(&mut self, path: &'static str, body: &str) -> Option<Pending<'static>> {
        let req = request("POST", path, body);
        let cmd = match dispatch(&POLICY, &req) {
            Ok(Call::Command(cmd)) => cmd,
            Ok(call) => panic!("not a command: {call:?}"),
            Err(e) => {
                self.refuse("command", "POST", path, e);
                return None;
            }
        };
        let now = self.now();
        let Some((pending, queued)) = self.slots.submit(cmd, now) else {
            self.queue_full(path);
            return None;
        };
        if self.cmd_chan.len() >= CMD_CHANNEL {
            // try_send failed: the Pending is dropped, which frees the slot.
            drop(pending);
            self.queue_full(path);
            return None;
        }
        self.cmd_chan.push_back(queued);
        Some(pending)
    }

    fn queue_full(&mut self, path: &'static str) {
        self.reached.queue_full = true;
        let ex = exchange(|buf| render_outcome(Outcome::QueueFull, buf));
        self.respond("command", "POST", path, ex);
    }

    /// The handler's wait is over (answered, or the deadline): the response comes from
    /// `finish()` alone.
    fn finish(&mut self, path: &'static str, pending: Pending<'static>) {
        let outcome = pending.finish();
        let ex = exchange(|buf| render_outcome(outcome, buf));
        self.respond("command", "POST", path, ex);
    }

    /// A user command route with a working core 1.
    fn command(&mut self, path: &'static str, body: &str) {
        if let Some(pending) = self.submit(path, body) {
            self.run_commands();
            self.finish(path, pending);
        }
    }

    /// Every slot is free, except the one a running factory reset holds for its Off.
    fn assert_no_slot_leaked(&self) {
        let free = self.slots.free_count();
        if self.flow.is_some() {
            assert!(free >= SLOTS - 1, "a slot leaked");
        } else {
            assert_eq!(free, SLOTS, "a slot leaked");
        }
    }

    /// A permanent limit other than the one in force, if the installer maximum leaves room.
    fn other_limit(&self) -> Option<u32> {
        let p = self.h.ch.settings().permanent_ma;
        let max = self.h.ch.config().installer_max_ma;
        if p >= MIN_LIMIT_MA + 1000 {
            Some(p - 1000)
        } else {
            (p + 1000 <= max).then_some(p + 1000)
        }
    }

    /// Core 1 stalls for `ms` (> the 1000 ms deadline) with a settings-changing command queued;
    /// the handler answers at the deadline; core 1 resumes and must not apply the command. The
    /// stalled snapshot reaches the WebSocket clients as unknown.
    fn stalled_limit(&mut self, ms: u64) {
        let Some(limit) = self.other_limit() else {
            return;
        };
        let before = self.h.ch.settings();
        let rev = self.h.ch.state(self.now()).settings_rev;
        let fresh = self.now().saturating_sub(self.snapshot.read_at_ms) <= PUBLISH_PERIOD_MS;
        let is_unknown = |f: &String| {
            f.starts_with(r#"{"type":"state""#) && f.contains(r#""status":{"kind":"unknown""#)
        };
        // Per client: how many frames it had, and whether it already showed the unknown state.
        let seen: Vec<(usize, bool)> = self
            .clients
            .iter()
            .map(|w| {
                let last_state = w
                    .frames
                    .iter()
                    .rev()
                    .find(|f| f.starts_with(r#"{"type":"state""#));
                (w.frames.len(), last_state.is_some_and(is_unknown))
            })
            .collect();
        let body = format!(r#"{{"limit_ma":{limit}}}"#);
        let Some(pending) = self.submit(PERMANENT, &body) else {
            return;
        };
        self.reached.stalled = true;
        self.h.jump(ms);
        // No loop turn ran for `ms`: a decrease waiting for core 1 gets that time back.
        if let Some((prev, until)) = self.model.installer_prev {
            self.model.installer_prev = Some((prev, until + ms));
            self.note_at(self.h.sent.len());
        }
        self.poll_ws();
        if fresh {
            for (w, (seen, already)) in self.clients.iter().zip(seen) {
                assert!(
                    already || w.frames[seen..].iter().any(is_unknown),
                    "a stalled core must show as unknown to the WebSocket: {:?}",
                    &w.frames[seen..]
                );
            }
        }
        self.finish(PERMANENT, pending);
        assert_eq!(self.last("command").status, 504);
        // Core 1 resumes.
        self.run_commands();
        assert_eq!(self.h.ch.settings(), before, "a 504 command was applied");
        assert_eq!(self.h.ch.state(self.now()).settings_rev, rev);
        self.h.advance(1);
        self.core1();
    }

    /// The client goes away with the command queued: the slot is freed and core 1 drops it.
    fn abandoned_limit(&mut self) {
        let Some(limit) = self.other_limit() else {
            return;
        };
        let before = self.h.ch.settings();
        let body = format!(r#"{{"limit_ma":{limit}}}"#);
        let Some(pending) = self.submit(PERMANENT, &body) else {
            return;
        };
        self.reached.abandoned = true;
        drop(pending);
        self.run_commands();
        assert_eq!(self.h.ch.settings(), before, "an abandoned command ran");
        self.assert_no_slot_leaked();
    }

    /// More commands than the channel holds, queued before core 1 runs: the rest is 503.
    fn burst(&mut self, n: u8) {
        let mut pending = Vec::new();
        let mut paths = Vec::new();
        for i in 0..n {
            let path = if i % 2 == 0 { PAUSE } else { RESUME };
            if let Some(p) = self.submit(path, "{}") {
                pending.push(p);
                paths.push(path);
            }
        }
        assert!(pending.len() <= CMD_CHANNEL);
        self.run_commands();
        for (p, path) in pending.into_iter().zip(paths) {
            self.finish(path, p);
        }
        self.assert_no_slot_leaked();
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
            safety_check_disabled: false,
            clock: match self.h.wall_clock {
                Some(_) => ClockStatus::Synced { last_sync_age_s: 0 },
                None => ClockStatus::Unset,
            },
            clock_jumped: false,
            storage_read_only: false,
            last_update_failed: false,
            pin_status: self.auth.pin_status(),
            commissioned: self.config.is_commissioned(),
            firmware_update: None,
            warnings: self.config.warnings(),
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
        let body = format!(r#"{{"max_current_ma":{max_ma},"phases":1}}"#);
        let header = self.header.clone();
        let req = req_with(header.as_deref(), "PUT", PATH, &body);
        let call = match dispatch(&POLICY, &req) {
            Ok(Call::Installer(InstallerCall::PutLimits(g), _)) => g,
            Ok(_) => panic!("not the limits route"),
            Err(e) => return self.refuse("limits", "PUT", PATH, e),
        };
        let now = self.now();
        let staged = self
            .auth
            .open(call, req.authorization, now)
            .and_then(|installer| {
                self.applier
                    .stage(&mut self.config, self.slots, now, installer)
            });
        match staged {
            Ok(ticket) => self.puts.push(PutWait { ticket }),
            Err(e) => self.refuse("limits", "PUT", PATH, e),
        }
        if self.flash_stall_ticks == 0 {
            self.flash_writer();
        }
    }

    fn poll_puts(&mut self) {
        let now = self.now();
        let mut waiting = Vec::new();
        for put in std::mem::take(&mut self.puts) {
            match self.applier.poll_put(&self.config, put.ticket, now) {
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
            Ok(Call::Installer(InstallerCall::GetLimits(g), _)) => g,
            Ok(_) => panic!("not the limits route"),
            Err(e) => return self.refuse("limits", "GET", PATH, e),
        };
        let now = self.now();
        match self.auth.open(call, req.authorization, now) {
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

    /// A PUT and a reset in the same instant, the PUT's write completing under the latch.
    fn put_then_reset(&mut self, max_ma: u32) {
        self.flash_stall_ticks = 2;
        self.put_limits(max_ma);
        self.factory_reset(PIN);
    }

    /// The reset handler's client goes away before the 202: the flow is dropped, which
    /// releases the latch and erases nothing.
    fn drop_reset(&mut self) {
        if self.flow.take().is_none() {
            return;
        }
        self.reached.flow_dropped = true;
        assert!(!self.slots.is_latched(), "a dropped flow kept the latch");
        assert!(!self.config.is_resetting(), "a dropped flow erased");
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
        match self.hub.admit(Interface::Station) {
            Ok(client) => self.clients.push(Ws {
                client,
                last_event_seq: None,
                frames: Vec::new(),
            }),
            Err(e) => {
                assert_eq!(self.clients.len(), MAX_CLIENTS, "refused below the cap");
                self.refuse("ws", "GET", "/api/v1/events", e);
            }
        }
    }

    fn ws_drop(&mut self) {
        self.clients.pop();
    }

    fn poll_ws(&mut self) {
        let ctx = self.context();
        let now = self.now();
        let snapshot = self.snapshot;
        let info = || {
            info_doc(
                "0.1.0",
                "2026-12-08.g1a2b3c4",
                [0x24, 0xa1, 0xb2, 0xa1, 0xb2, 0xc3],
                SETTINGS,
                FlashErases::default(),
                None,
                NetworkView::default(),
            )
        };
        let mut seen = Vec::new();
        for ws in &mut self.clients {
            let mut buf = [0u8; api::ws::FRAME_BUF];
            while let Some(n) = ws
                .client
                .poll(now, &snapshot, &ctx, info, &mut buf)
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
                } else if !frame.starts_with(r#"{"type":"info","info":"#) {
                    assert!(frame.starts_with(r#"{"type":"state","seq":"#), "{frame}");
                }
                seen.push(frame.clone());
                ws.frames.push(frame);
            }
        }
        for frame in seen {
            let (schema, case) = if frame.starts_with(r#"{"type":"info""#) {
                ("WsInfo", "info".to_owned())
            } else if frame.starts_with(r#"{"type":"event""#) {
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

    /// Between two turns of the loop: the charger never runs more than the accepted installer
    /// maximum (after the lag of a decrease), and nothing but a decrease and no wake-up happens
    /// while the factory-reset latch is held.
    fn check_tick(&mut self) {
        let now = self.now();
        let running_ma = self.h.ch.config().installer_max_ma;
        assert!(
            running_ma <= self.model.installer_ma_at(now),
            "the charger runs {running_ma} mA, the manager accepted {} mA ({:?}) at {now}",
            self.model.installer_ma,
            self.model.installer_prev
        );
        if self.slots.is_latched() {
            let watch = *self.latch_watch.get_or_insert(LatchWatch {
                from_frame: self.h.sent.len(),
                installer_max_ma: running_ma,
            });
            if self
                .latch_watch
                .is_some_and(|w| w.from_frame == self.h.sent.len())
            {
                self.reached.reset_charging |= self.charging();
            }
            // The running value at the latch, not accepted + lag: an increase must not run at
            // all, and a decrease only lowers it (the accepted-value check above bounds that).
            assert!(
                running_ma <= watch.installer_max_ma,
                "the installer maximum rose to {running_ma} mA under the reset latch (was {})",
                watch.installer_max_ma
            );
            let woke = self.h.sent[watch.from_frame..]
                .iter()
                .find(|s| matches!(s.body.as_str(), "FE" | "SB"));
            assert!(woke.is_none(), "a wake-up under the reset latch: {woke:?}");
        } else {
            self.latch_watch = None;
        }
        if let Some((_, until)) = self.model.temporary {
            self.reached.temporary_expired_charging |=
                now >= until && now < until + 2000 && self.charging();
        }
    }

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
            let bounds = self
                .timeline
                .iter()
                .rev()
                .find(|(from, _)| *from <= i)
                .map_or(self.timeline[0].1, |(_, b)| *b);
            let permitted = bounds.permitted_ma(s.at_ms, cable_ma);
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
                    "{} at {} above the permitted {permitted} mA ({bounds:?})",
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
            // The window runs from Nova's `$FS` that opened the relay and from Nova's start,
            // across controller reboots (D11).
            let opened = transitions[..j]
                .iter()
                .rev()
                .find(|t| t.cause == Cause::Nova && t.to == 0xFE && matches!(t.from, 0x01..=0x03))
                .map(|t| t.at_ms);
            let started = self
                .starts
                .iter()
                .rev()
                .find(|s| **s <= wake.at_ms)
                .copied();
            for from in opened.into_iter().chain(started) {
                assert!(
                    wake.at_ms - from >= MIN_OFF_MS,
                    "relay closed at {} within the minimum off time from {from}",
                    wake.at_ms
                );
            }
        }
        self.checked_transitions = transitions.len();
    }

    /// Invariants that hold between operations.
    fn check_state(&self) {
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

    /// The line is restored, the flash works and everything settles; then what must hold at rest.
    fn settle(&mut self) {
        self.h.ctl.mute = false;
        self.flash_ok = true;
        self.advance(130_000);
        self.check_state();
        // A latch or a reset still held after 130 s is a leak: the erase ends in a restart.
        assert!(
            !self.slots.is_latched() && !self.config.is_resetting(),
            "the reset latch is still held after the settle"
        );
        {
            assert!(
                !self.applier.apply_pending(),
                "an accepted installer maximum never reached the charger"
            );
            assert_eq!(
                self.h.ch.config().installer_max_ma,
                self.config.accepted_installer_max_ma()
            );
            // An active controller runs at most what is permitted now.
            let cable_ma = u32::from(self.h.ctl.max_a()) * 1000;
            let permitted = self.model.permitted_ma(self.now(), cable_ma);
            if matches!(self.h.ctl.state, 0x01..=0x03) && permitted >= MIN_LIMIT_MA {
                assert!(
                    u32::from(self.h.ctl.capacity_a) * 1000 <= permitted,
                    "the controller runs {} A, {permitted} mA permitted",
                    self.h.ctl.capacity_a
                );
            }
            // The stop path is never wedged.
            self.command(MODE, r#"{"mode":"off"}"#);
            assert_eq!(
                self.last("command").status,
                200,
                "{:?}",
                self.last("command")
            );
            self.advance(2000);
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

// ---- the walkthroughs ----------------------------------------------------------------------

const MODE: &str = "/api/v1/commands/mode";
const PERMANENT: &str = "/api/v1/commands/permanent-limit";
const TEMPORARY: &str = "/api/v1/commands/temporary-limit";
const CLEAR: &str = "/api/v1/commands/clear-temporary-limit";
const PAUSE: &str = "/api/v1/commands/pause";
const RESUME: &str = "/api/v1/commands/resume";

/// A unit claimed, logged in, commissioned at `max_ma` and charging with a clock.
fn charging_unit(max_ma: u32) -> Unit {
    let mut u = Unit::fresh();
    u.advance(1000);
    u.claim(PIN);
    u.login(PIN);
    u.put_limits(max_ma);
    u.advance(2000);
    assert_eq!(u.last("limits").status, 200, "{:?}", u.last("limits"));
    u.h.set_wall_clock(1_800_000_000);
    u.advance(70_000);
    assert!(u.charging(), "{:?}", u.h.status());
    u
}

#[test]
fn scenario_claim_login_commission_limit_flood_off_reset_restart() {
    let mut u = Unit::fresh();
    for _ in 0..MAX_CLIENTS {
        u.ws_connect();
    }
    u.ws_connect();
    assert_eq!(u.last("ws").status, 503, "the fifth client");
    assert_eq!(u.clients.len(), MAX_CLIENTS);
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
        r#"{"max_current_ma":24000,"phases":1,"phases_defaulted":false,"saved":true,"apply_pending":false}"#
    );
    assert_eq!(u.h.ch.config().installer_max_ma, 24_000);
    assert_eq!(u.h.ch.settings().permanent_ma, 24_000);
    u.get_limits();
    assert_eq!(u.last("limits").status, 200);
    // The vehicle charges again only after the 30 s dwell from the `$FS`.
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

    // Pause/resume flood at 10 Hz: one `$FS`, no `$FE` before the 30 s dwell.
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
    u.settle();
}

/// The ring behind a [`ConsoleSource`], as the firmware's static one is: one short lock per call.
struct E2eConsole {
    ring: std::cell::RefCell<api::console::Ring>,
}

impl api::console::ConsoleSource for E2eConsole {
    fn boot_id(&self) -> u32 {
        0xfeed_0001
    }

    fn rapi_console(&self) -> bool {
        false
    }

    fn with_ring<R>(&self, f: impl FnOnce(&api::console::Ring) -> R) -> R {
        f(&self.ring.borrow())
    }
}

/// `m1-debug-console` 3.2: a console subscription over the event stream of a charging unit,
/// with the frames the link really wrote: subscribe, receive lines, then subscribe again with the
/// cursor and boot identifier of the last message and receive only what came after.
#[test]
fn scenario_console_subscription_round_trip_over_the_event_stream() {
    let mut u = charging_unit(24_000);
    u.ws_connect();
    let console = E2eConsole {
        ring: std::cell::RefCell::new(api::console::Ring::new()),
    };
    let log_sent = |from: usize, u: &Unit| {
        for frame in &u.h.sent[from..] {
            let line = format!("{} rapi: TX {}", frame.at_ms, frame.body);
            console.ring.borrow_mut().write_line(line.as_bytes());
        }
    };
    log_sent(0, &u);
    let mut logged = u.h.sent.len();
    assert!(logged > 5, "the charge produced frames");

    let ctx = u.context();
    let snapshot = u.snapshot;
    let info = || {
        info_doc(
            "0.1.0",
            "2026-12-08.g1a2b3c4",
            [0x24, 0xa1, 0xb2, 0xa1, 0xb2, 0xc3],
            SETTINGS,
            FlashErases::default(),
            None,
            NetworkView::default(),
        )
    };
    // Read every message the session holds, one console message per 500 ms.
    let read = |u: &mut Unit, text: &mut String| -> (u32, String) {
        let mut next = 0;
        let mut boot = String::new();
        for _ in 0..20 {
            u.advance(500);
            let now = u.now();
            let mut buf = [0u8; api::ws::FRAME_BUF];
            while let Some(n) = u.clients[0]
                .client
                .poll_with_console(now, &snapshot, &ctx, info, &console, &mut buf)
                .expect("a frame fits its buffer")
            {
                let frame = String::from_utf8(buf[..n].to_vec()).expect("JSON is UTF-8");
                if frame.starts_with(r#"{"type":"console""#) {
                    assert!(frame.len() <= api::ws::FRAME_BUF);
                    text.push_str(&decode_console(&frame));
                    next = between(&frame, r#""next":"#, ",").parse().expect("next");
                    boot = between(&frame, r#""boot":""#, "\"").to_owned();
                    sample_once(
                        "WsConsole",
                        "e2e_console",
                        &Exchange {
                            status: 200,
                            retry_after_s: None,
                            body: frame,
                        },
                    );
                }
            }
        }
        (next, boot)
    };

    // 1. Subscribe without a cursor: the replay from the oldest line.
    let c = &u.clients[0].client;
    assert_eq!(
        c.on_client_frame(true, br#"{"console":{}}"#),
        api::ws::ClientAction::Ignore
    );
    let mut replay = String::new();
    let (next, boot) = read(&mut u, &mut replay);
    assert!(replay.contains(" rapi: TX "), "{replay}");
    assert_eq!(next, console.ring.borrow().head(), "the replay caught up");
    // The unit goes on for a while; its new frames are logged.
    u.advance(5000);
    log_sent(logged, &u);
    logged = u.h.sent.len();
    assert!(logged > 0);

    // 2. Subscribe again with the cursor of the last message: only what came after it.
    let sub = format!(r#"{{"console":{{"after":{next},"boot":"{boot}"}}}}"#);
    assert_eq!(
        u.clients[0].client.on_client_frame(true, sub.as_bytes()),
        api::ws::ClientAction::Ignore
    );
    let mut later = String::new();
    let (next2, boot2) = read(&mut u, &mut later);
    assert_eq!(boot2, boot);
    assert!(next2 > next);
    assert!(!later.is_empty() && later.ends_with('\n'));
    // The lines after `next` in the ring are exactly the later text.
    let ring = console.ring.borrow();
    let mut all = [0u8; api::console::RING_BYTES];
    let api::console::Piece::Copied(n) = ring.copy_from(next, &mut all) else {
        panic!("the cursor is still held");
    };
    assert_eq!(
        later,
        String::from_utf8_lossy(&all[..n]),
        "the second subscription sees exactly the newer lines"
    );
    u.settle();
}

/// The text of a console frame with its JSON escapes undone.
fn decode_console(frame: &str) -> String {
    let at = frame.find(r#""text":""#).expect("text") + 8;
    let raw = &frame[at..frame.len() - 2];
    let mut out = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next().expect("an escape") {
                'n' => out.push('\n'),
                e => out.push(e),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[test]
fn scenario_factory_reset_during_a_charge() {
    let mut u = charging_unit(24_000);
    u.ws_connect();
    u.advance(1000);
    assert!(u.charging());
    let from = u.h.sent.len();
    u.factory_reset(PIN);
    u.advance(300);
    assert!(u.slots.is_latched(), "the PIN matched");
    assert!(u.reached.reset_charging, "latched while charging");
    // The charger is paused by the reset's Off, then the erase and the restart.
    u.advance(20_000);
    assert_eq!(u.last("reset").status, 202, "{:?}", u.last("reset"));
    assert_eq!(u.restarts, 1);
    assert!(u.count_from(from, "FS") >= 1, "the charge was paused");
    assert_eq!(u.count_from(from, "FE"), 0, "no wake-up until the restart");
    assert!(u.flash.is_empty(), "{:?}", u.flash.keys());
    u.advance(70_000);
    assert_eq!(u.count_from(from, "FE"), 0, "an erased unit stays paused");
    u.settle();
}

/// A decrease accepted just before a reset still reaches the charger under the latch; an
/// increase does not (design D3, safety review of 4.5).
#[test]
fn scenario_installer_changes_around_a_reset() {
    let mut u = charging_unit(24_000);
    u.put_then_reset(16_000);
    for _ in 0..40 {
        u.advance(TICK_MS);
        if u.h.ch.config().installer_max_ma == 16_000 {
            break;
        }
    }
    assert_eq!(u.restarts, 0, "the reset ran on");
    assert!(u.slots.is_latched(), "the decrease ran after the latch");
    assert_eq!(u.h.ch.config().installer_max_ma, 16_000);
    u.advance(20_000);
    assert_eq!(u.restarts, 1);

    let mut u = charging_unit(16_000);
    u.put_then_reset(32_000);
    for _ in 0..30 {
        u.advance(TICK_MS);
        if u.slots.is_latched() && u.restarts == 0 {
            assert_eq!(
                u.h.ch.config().installer_max_ma,
                16_000,
                "an increase ran under the latch"
            );
        }
    }
    u.advance(20_000);
    assert_eq!(u.restarts, 1);
    assert!(u.reached.reset_charging);
}

/// A reset that is dropped before the 202 releases the latch and erases nothing; the stop path
/// still works.
#[test]
fn scenario_a_dropped_reset_changes_nothing() {
    let mut u = charging_unit(24_000);
    u.factory_reset(PIN);
    u.advance(300);
    assert!(u.slots.is_latched());
    u.drop_reset();
    u.advance(15_000);
    assert_eq!(u.restarts, 0);
    assert!(!u.flash.is_empty(), "nothing was erased");
    assert_eq!(u.h.ch.config().installer_max_ma, 24_000);
    u.settle();
}

/// A temporary limit above the permanent one runs for 60 s, then the permanent limit is back.
#[test]
fn scenario_a_higher_temporary_limit_ends_while_charging() {
    let mut u = charging_unit(24_000);
    u.command(PERMANENT, r#"{"limit_ma":10000}"#);
    u.advance(3000);
    assert_eq!(u.h.ctl.capacity_a, 10);
    u.command(TEMPORARY, r#"{"limit_ma":16000,"duration_s":60}"#);
    assert_eq!(u.last("command").status, 200, "{:?}", u.last("command"));
    u.advance(3000);
    assert_eq!(u.h.ctl.capacity_a, 16);
    u.advance(60_000);
    assert!(u.charging());
    assert_eq!(u.h.ctl.capacity_a, 10, "the temporary limit ended");
    assert!(u.reached.temporary_expired_charging);
    u.settle();
}

#[test]
fn scenario_stalled_abandoned_and_burst_commands() {
    let mut u = charging_unit(24_000);
    u.ws_connect();
    u.advance(2000);
    u.stalled_limit(1500);
    u.abandoned_limit();
    u.burst(6);
    assert!(u.reached.queue_full, "a full channel is 503 busy");
    let busy = u
        .log
        .iter()
        .filter(|l| l.label == "command" && l.status == 503);
    assert_eq!(busy.count(), 6 - CMD_CHANNEL);
    // Everything still works after them.
    u.command(PERMANENT, r#"{"limit_ma":12000}"#);
    assert_eq!(u.last("command").status, 200);
    u.settle();
}

// ---- the random interleavings ----------------------------------------------------------------

#[derive(Clone, Debug)]
enum Act {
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
    PutThenReset(u32),
    DropReset,
    Restart,
    Mute(bool),
    LocalSleep,
    LocalWake,
    WsConnect,
    WsDrop,
    GetState,
    Stalled(u64),
    Abandoned,
    Burst(u8),
    FlashOk(bool),
}

fn act() -> impl Strategy<Value = Act> {
    prop_oneof![
        8 => (1u64..20_000).prop_map(Act::Advance),
        3 => (60_000u64..130_000).prop_map(Act::Advance),
        2 => Just(Act::Claim),
        3 => any::<bool>().prop_map(Act::Login),
        1 => Just(Act::Logout),
        4 => prop_oneof![Just(0u32), 5000u32..90_000, Just(32_000), Just(16_000), Just(12_000)]
            .prop_map(Act::Commission),
        1 => Just(Act::GetLimits),
        2 => any::<bool>().prop_map(Act::Mode),
        2 => Just(Act::Pause),
        2 => Just(Act::Resume),
        3 => (0u32..40_000).prop_map(Act::Limit),
        2 => (0u32..40_000, 0u32..4000).prop_map(|(l, d)| Act::Temporary(l, d)),
        2 => (6000u32..24_000, 60u32..200).prop_map(|(l, d)| Act::Temporary(l, d)),
        1 => Just(Act::ClearTemporary),
        2 => (2u8..40).prop_map(Act::Flood),
        1 => Just(Act::Clock),
        2 => any::<bool>().prop_map(Act::Reset),
        2 => prop_oneof![6000u32..24_000, Just(32_000u32)].prop_map(Act::PutThenReset),
        1 => Just(Act::DropReset),
        1 => Just(Act::Restart),
        1 => any::<bool>().prop_map(Act::Mute),
        1 => Just(Act::LocalSleep),
        1 => Just(Act::LocalWake),
        2 => Just(Act::WsConnect),
        1 => Just(Act::WsDrop),
        1 => Just(Act::GetState),
        2 => (1001u64..3000).prop_map(Act::Stalled),
        2 => Just(Act::Abandoned),
        2 => (3u8..9).prop_map(Act::Burst),
        1 => any::<bool>().prop_map(Act::FlashOk),
    ]
}

fn run(u: &mut Unit, a: Act) {
    match a {
        Act::Advance(ms) => u.advance(ms),
        Act::Claim => u.claim(PIN),
        Act::Login(good) => u.login(if good { PIN } else { "000000" }),
        Act::Logout => u.logout(),
        Act::Commission(ma) => u.put_limits(ma),
        Act::GetLimits => u.get_limits(),
        Act::Mode(off) => u.command(
            MODE,
            if off {
                r#"{"mode":"off"}"#
            } else {
                r#"{"mode":"normal"}"#
            },
        ),
        Act::Pause => u.command(PAUSE, "{}"),
        Act::Resume => u.command(RESUME, "{}"),
        Act::Limit(ma) => u.command(PERMANENT, &format!(r#"{{"limit_ma":{ma}}}"#)),
        Act::Temporary(ma, s) => u.command(
            TEMPORARY,
            &format!(r#"{{"limit_ma":{ma},"duration_s":{}}}"#, s.max(60)),
        ),
        Act::ClearTemporary => u.command(CLEAR, "{}"),
        Act::Flood(n) => {
            for i in 0..n {
                u.command(if i % 2 == 0 { PAUSE } else { RESUME }, "{}");
                u.advance(100);
            }
        }
        Act::Clock => {
            let t = 1_800_000_000 + u.now() / 1000;
            u.h.set_wall_clock(t);
        }
        Act::Reset(good) => u.factory_reset(if good { PIN } else { "000000" }),
        Act::PutThenReset(ma) => u.put_then_reset(ma),
        Act::DropReset => u.drop_reset(),
        Act::Restart => u.restart(),
        Act::Mute(m) => u.h.ctl.mute = m,
        Act::LocalSleep => {
            if !u.h.ctl.mute && !u.h.ctl.boot_locked && matches!(u.h.ctl.state, 1..=3) {
                let at = u.h.ctl.sleep_by_itself(u.now(), Cause::Button);
                u.h.inject(&at);
            }
        }
        Act::LocalWake => {
            if !u.h.ctl.mute && !u.h.ctl.boot_locked && u.h.ctl.state == 0xFE {
                let at = u.h.ctl.wake_by_itself(u.now());
                u.h.inject(&at);
            }
        }
        Act::WsConnect => u.ws_connect(),
        Act::WsDrop => u.ws_drop(),
        Act::GetState => u.get_state(),
        Act::Stalled(ms) => u.stalled_limit(ms),
        Act::Abandoned => u.abandoned_limit(),
        Act::Burst(n) => u.burst(n),
        Act::FlashOk(ok) => u.flash_ok = ok,
    }
}

/// What the random cases exercised, summed over all of them (checked against minimums, so the
/// oracles are known to have seen the interesting paths).
#[derive(Default, Debug)]
struct Coverage {
    cases: usize,
    claimed: usize,
    commissioned: usize,
    sc_frames: usize,
    fs_from_active: usize,
    fe_frames: usize,
    temporary: usize,
    gateway_504: usize,
    reset_accepted: usize,
    restarts: usize,
    ws_events: usize,
    too_many_clients: usize,
    temporary_expired_charging: usize,
    decrease_charging: usize,
    decrease_latched: usize,
    queue_full: usize,
    reset_charging: usize,
    abandoned: usize,
    flow_dropped: usize,
}

impl Coverage {
    fn add(&mut self, u: &Unit) {
        let any = |f: &dyn Fn(&Logged) -> bool| usize::from(u.log.iter().any(f));
        let r = u.reached;
        self.cases += 1;
        self.claimed += any(&|l| l.label == "pin" && l.status == 200);
        self.commissioned += usize::from(u.timeline.iter().any(|(_, b)| b.installer_ma > 0));
        self.sc_frames += usize::from(u.h.sent.iter().any(|s| s.body.starts_with("SC ")));
        // A pause of a running charge after the start (the first `$FS` is the unit's own).
        self.fs_from_active += usize::from(u.h.ctl.transitions.iter().any(|t| {
            t.at_ms > 5000
                && t.cause == Cause::Nova
                && t.to == 0xFE
                && matches!(t.from, 0x01..=0x03)
        }));
        self.fe_frames += usize::from(u.count_from(0, "FE") > 0);
        self.temporary += usize::from(u.timeline.iter().any(|(_, b)| b.temporary.is_some()));
        self.gateway_504 += any(&|l| l.label == "command" && l.status == 504);
        self.reset_accepted += any(&|l| l.label == "reset" && l.status == 202);
        self.restarts += usize::from(u.restarts > 0);
        self.ws_events += usize::from(u.clients.iter().any(|w| w.last_event_seq.is_some()));
        self.too_many_clients += any(&|l| l.label == "ws");
        self.temporary_expired_charging += usize::from(r.temporary_expired_charging);
        self.decrease_charging += usize::from(r.decrease_charging);
        self.decrease_latched += usize::from(r.decrease_latched);
        self.queue_full += usize::from(r.queue_full);
        self.reset_charging += usize::from(r.reset_charging);
        self.abandoned += usize::from(r.abandoned);
        self.flow_dropped += usize::from(r.flow_dropped);
    }
}

/// 32 bytes of seed from a text.
fn seed_bytes(text: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, b) in text.bytes().enumerate() {
        out[i % 32] = out[i % 32].wrapping_mul(31).wrapping_add(b);
    }
    out
}

#[test]
fn no_sequence_exceeds_the_permitted_current_or_closes_the_relay_early() {
    use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};
    let coverage = std::cell::RefCell::new(Coverage::default());
    // A fixed seed, so the coverage minimums below are stable. PROPTEST_RNG_SEED (any text)
    // explores another one locally; they are not asserted then.
    let seed = std::env::var("PROPTEST_RNG_SEED").ok();
    let rng = match &seed {
        Some(text) => TestRng::from_seed(RngAlgorithm::ChaCha, &seed_bytes(text)),
        None => TestRng::from_seed(RngAlgorithm::ChaCha, &seed_bytes("nova-e2e-1")),
    };
    let mut runner = TestRunner::new_with_rng(
        Config {
            cases: 400,
            ..Config::default()
        },
        rng,
    );
    runner
        .run(
            &(0u8..4, prop::collection::vec(act(), 1..40)),
            |(setup, acts)| {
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
                for a in acts {
                    run(&mut u, a);
                    u.check_wire();
                    u.check_state();
                }
                u.settle();
                coverage.borrow_mut().add(&u);
                Ok(())
            },
        )
        .unwrap();
    let c = coverage.into_inner();
    eprintln!("{c:?}");
    if seed.is_some() {
        return;
    }
    // About a third of what this fixed seed reaches in 400 cases (claimed 343, commissioned 270,
    // `$SC` 227, pause of a charge 191, `$FE` 162, temporary limits 52, stalled cores 100, resets
    // 128, restarts 183, events 118, decrease while charging 14, under the latch 25, full channel
    // 197, reset while charging 23, abandoned 87, dropped flow 10). A temporary limit ending
    // while charging and the fifth WebSocket client are covered by scenarios, not counted.
    assert!(c.claimed >= 110, "claims");
    assert!(c.commissioned >= 85, "commissionings");
    assert!(c.sc_frames >= 70, "`$SC` frames");
    assert!(c.fs_from_active >= 60, "`$FS` from an active controller");
    assert!(c.fe_frames >= 50, "`$FE` frames");
    assert!(c.temporary >= 15, "temporary limits");
    assert!(c.gateway_504 >= 30, "stalled core");
    assert!(c.reset_accepted >= 40, "factory resets");
    assert!(c.restarts >= 60, "restarts");
    assert!(c.ws_events >= 35, "WebSocket events");
    assert!(
        c.decrease_charging >= 4,
        "installer decrease while charging"
    );
    assert!(
        c.decrease_latched >= 8,
        "installer decrease under the latch"
    );
    assert!(c.queue_full >= 60, "a full command channel");
    assert!(c.reset_charging >= 7, "a reset while charging");
    assert!(c.abandoned >= 28, "an abandoned command");
    assert!(c.flow_dropped >= 3, "a dropped reset");
}
