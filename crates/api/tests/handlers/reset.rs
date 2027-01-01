//! Task 4.6: factory reset and restart, L1. The real `Charger` behind the harness (its frames
//! checked by the fake controller's oracles), the real `InstallerAuth`, `Slots` and
//! `ConfigManager`; the glue (channel, clock, flash writer) is played by the test. Every response
//! goes through `assert_declared`.
use api::auth::Authorized;
use api::command::{render_outcome, Outcome};
use api::error::ApiError;
use api::installer_auth::{InstallerAuth, LoginStep, PinPoll};
use api::pin::STEP_ITERATIONS;
use api::queue::{Latch, QueuedCommand, Slots, SLOTS};
use api::reset::{self, Progress, ResetFlow, PAUSE_WAIT_MS};
use api::route::{dispatch, Call, FactoryReset, Gated};
use api::state::Snapshot;
use config::{
    encode, validate_installer, ConfigManager, OpResult, PinStatus, Record, RecordKey, Step,
};
use evse_core::charger::{
    Accepted, ChargeStatus, Command, LinkStatus, Mode, PauseCause, Rejected, UserSettings,
};

use crate::charger_support::{by_nova, ChargerHarness};
use crate::commands::charging;
use crate::contract::assert_declared;
use crate::link_support::{FakeController, Override};
use crate::samples::{error_exchange, exchange, request, sample, Exchange, POLICY};

/// The reset from the button of the board.
pub mod at_board;

const PIN: &str = "482916";
const RESET: &str = "/api/v1/installer/factory-reset";
const RESTART: &str = "/api/v1/installer/restart";
const CONFIRMED: &str = r#"{"confirm":"factory-reset","current_pin":"482916"}"#;
const WRONG: &str = r#"{"confirm":"factory-reset","current_pin":"000000"}"#;

/// The installer side of the glue: auth, the config manager and one session. The [`Slots`] are
/// a separate local of each test, as the firmware's `static` is.
struct Rig {
    auth: InstallerAuth,
    config: ConfigManager,
    header: Vec<u8>,
}

impl Rig {
    /// A claimed unit with one installer session.
    fn new() -> Self {
        let mut rig = Self::unclaimed();
        let body = format!(r#"{{"new_pin":"{PIN}"}}"#);
        let req = request("POST", "/api/v1/auth/pin", &body);
        let Call::SetPin(gated) = dispatch(&POLICY, &req).unwrap() else {
            panic!("not the PIN route")
        };
        rig.auth.set_pin(gated, None, 0, [7; 16], 1000).unwrap();
        rig.finish_pin_write();
        rig.header = rig.login(PIN);
        rig
    }

    fn with_config(config: ConfigManager) -> Self {
        Rig {
            header: Vec::new(),
            auth: InstallerAuth::from_config(&config),
            config,
        }
    }

    fn unclaimed() -> Self {
        Self::with_config(ConfigManager::load(&[], [1, 2, 3]))
    }

    /// Commissioned, credentials record missing.
    fn lost_credentials() -> Self {
        let installer = encode(&Record::Installer(validate_installer(32000, 1).unwrap())).unwrap();
        Self::with_config(ConfigManager::load(
            &[(RecordKey::Installer, &installer)],
            [1, 2, 3],
        ))
    }

    fn finish_pin_write(&mut self) {
        for _ in 0..100 {
            match self.auth.poll_pin(0, STEP_ITERATIONS) {
                PinPoll::Stage(c) => {
                    let r = self.config.stage_credentials(c);
                    self.auth.staged(r);
                }
                PinPoll::Done(_, r) => {
                    r.unwrap();
                    return;
                }
                PinPoll::Idle | PinPoll::Yield => {}
            }
            match self.config.poll_write(0) {
                Some(Step::History(op)) => panic!("no history here: {op:?}"),
                Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
                Some(Step::Run(op)) => {
                    if let Some(c) = self.config.done(0, op.key(), OpResult::unlatched(true)) {
                        self.auth.completed(c);
                    }
                }
                Some(Step::Report(c)) => self.auth.completed(c),
                None => {}
            }
        }
        panic!("the PIN write never ended");
    }

    fn login(&mut self, pin: &str) -> Vec<u8> {
        let body = format!(r#"{{"pin":"{pin}"}}"#);
        let req = request("POST", "/api/v1/auth/login", &body);
        let Call::Login(gated) = dispatch(&POLICY, &req).unwrap() else {
            panic!("not the login route")
        };
        let mut login = self.auth.begin_login(gated, 0).unwrap();
        loop {
            match self
                .auth
                .step_login(login, STEP_ITERATIONS, 0, || [9; 16])
                .unwrap()
            {
                LoginStep::Pending(next) => login = next,
                LoginStep::Session(t) => return format!("Bearer {}", t.as_str()).into_bytes(),
            }
        }
    }

    /// The gated reset call; the router refuses nothing here.
    fn reset_call<'a>(
        body: &'a str,
        header: Option<&'a [u8]>,
    ) -> Gated<'a, FactoryReset, Authorized> {
        let mut req = request("POST", RESET, body);
        req.authorization = header;
        let Ok(Call::FactoryReset(g)) = dispatch(&POLICY, &req) else {
            panic!("not the reset route")
        };
        g
    }

    /// `ResetFlow::begin` with `header` (`None`: no token).
    fn begin_as<'s>(
        &mut self,
        slots: &'s Slots,
        body: &str,
        header: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<ResetFlow<'s>, ApiError> {
        let gated = Self::reset_call(body, header);
        ResetFlow::begin(&mut self.auth, gated, header, now_ms, slots)
    }

    fn begin<'s>(
        &mut self,
        slots: &'s Slots,
        body: &str,
        now_ms: u64,
    ) -> Result<ResetFlow<'s>, ApiError> {
        let header = self.header.clone();
        self.begin_as(slots, body, Some(&header), now_ms)
    }

    fn restart(&mut self, slots: &Slots, header: Option<&[u8]>, now_ms: u64) -> Exchange {
        let mut req = request("POST", RESTART, "{}");
        req.authorization = header;
        let Call::Restart(g) = dispatch(&POLICY, &req).unwrap() else {
            panic!("not restart")
        };
        let ex = match reset::restart(&mut self.auth, g, header, now_ms, slots) {
            Ok(_restart) => exchange(reset::render_accepted),
            Err(e) => error_exchange(e),
        };
        assert_declared("POST", RESTART, &ex);
        sample("Empty", &format!("restart_{}", ex.status), &ex);
        ex
    }

    /// The flash writer, as the glue runs it: the erase starts once ordered.
    fn run_flash_writer(&mut self, slots: &Slots, now_ms: u64) {
        if slots.erase_ordered() {
            self.config.factory_reset(now_ms);
        }
        match self.config.poll_write(now_ms) {
            Some(Step::History(op)) => panic!("no history here: {op:?}"),
            Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
            Some(Step::Run(op)) => {
                let _ = self
                    .config
                    .done(now_ms, op.key(), OpResult::unlatched(true));
            }
            Some(Step::Report(_)) | None => {}
        }
    }
}

/// A refusal of the reset route: declared by the contract, sampled, returned.
fn declared(e: ApiError) -> Exchange {
    let ex = error_exchange(e);
    assert_declared("POST", RESET, &ex);
    sample("Empty", &format!("reset_{}", ex.status), &ex);
    ex
}

fn snapshot(h: &ChargerHarness) -> Snapshot {
    Snapshot::read(&h.ch, h.now)
}

fn apply(h: &mut ChargerHarness, cmd: Command) -> Result<Accepted, Rejected> {
    h.command(cmd).map(|settings_rev| Accepted { settings_rev })
}

/// A user command from the glue: queued through the slots, run by the loop if it was queued,
/// rendered from the outcome and checked against the contract.
fn user_command(
    slots: &Slots,
    h: &mut ChargerHarness,
    path: &str,
    cmd: Command,
    case: &str,
) -> Exchange {
    let outcome = match slots.submit(cmd, h.now) {
        None => Outcome::QueueFull,
        Some((pending, queued)) => {
            slots.run(&queued, h.now, |cmd| apply(h, cmd));
            pending.finish()
        }
    };
    let ex = exchange(|buf| render_outcome(outcome, buf));
    assert_declared("POST", path, &ex);
    sample("CommandAccepted", case, &ex);
    ex
}

const BUSY: (u16, &str) = (503, r#"{"error":{"code":"busy"}}"#);

fn status_body(ex: &Exchange) -> (u16, &str) {
    (ex.status, ex.body.as_str())
}

/// Drives a flow to its end the way the glue does: Off applied on the real charger through the
/// slots, a snapshot read at each poll, and the 202 written while the erase order is held.
fn drive(
    rig: &mut Rig,
    slots: &Slots,
    body: &str,
    h: &mut ChargerHarness,
    tick_ms: u64,
) -> Result<(), ApiError> {
    drive_with(rig, slots, body, h, tick_ms, false)
}

/// [`drive`]; with `split`, the firmware's way (`reset_path.rs`, design D3): each poll
/// `settle`s (under its lock there), then `hash`es one step outside it.
fn drive_with(
    rig: &mut Rig,
    slots: &Slots,
    body: &str,
    h: &mut ChargerHarness,
    tick_ms: u64,
    split: bool,
) -> Result<(), ApiError> {
    let mut flow = rig.begin(slots, body, h.now)?;
    for _ in 0..1000 {
        let progress = if split {
            flow.settle(&mut rig.auth, &snapshot(h), h.now)
        } else {
            flow.step(&mut rig.auth, &snapshot(h), h.now, STEP_ITERATIONS)
        };
        match progress? {
            Progress::Yield if split && flow.hash(STEP_ITERATIONS) => {}
            Progress::Send(queued) => {
                assert_eq!(queued.command, Command::SetMode(Mode::Off));
                assert!(slots.run(&queued, h.now, |cmd| apply(h, cmd)));
            }
            Progress::Yield => h.advance(tick_ms),
            Progress::Accepted(order) => {
                assert_eq!(slots.latch(), Latch::EraseAccepted);
                let ex = exchange(reset::render_accepted);
                assert_declared("POST", RESET, &ex);
                sample("Empty", "reset_accepted", &ex);
                assert_eq!(status_body(&ex), (202, "{}"));
                assert!(!slots.erase_ordered(), "nothing erased before the 202");
                drop(order);
                assert!(slots.erase_ordered());
                return Ok(());
            }
        }
    }
    panic!("the reset neither accepted nor failed");
}

/// Runs the PIN check and applies the reset's Off on the charger without exchanging any frame,
/// then collects the reply: the flow waits for the proof of the pause from `h.now`.
fn reset_until_off<'s>(rig: &mut Rig, slots: &'s Slots, h: &mut ChargerHarness) -> ResetFlow<'s> {
    let mut flow = rig.begin(slots, CONFIRMED, h.now).unwrap();
    let queued = loop {
        match flow
            .step(&mut rig.auth, &snapshot(h), h.now, STEP_ITERATIONS)
            .unwrap()
        {
            Progress::Send(q) => break q,
            Progress::Yield => {}
            Progress::Accepted(_) => panic!("accepted before Off"),
        }
    };
    assert_eq!(slots.latch(), Latch::Pausing);
    assert!(slots.run(&queued, h.now, |cmd| {
        h.mode_off = true;
        h.ch.command(h.now, cmd)
    }));
    let r = flow.step(&mut rig.auth, &snapshot(h), h.now, 1);
    assert!(matches!(r, Ok(Progress::Yield)), "{r:?}");
    flow
}

/// One step of a flow waiting for the proof of the pause; `true` when accepted (the erase order
/// is dropped at once, as a glue whose 202 was written).
fn proven(flow: &mut ResetFlow<'_>, rig: &mut Rig, h: &ChargerHarness) -> bool {
    match flow.step(&mut rig.auth, &snapshot(h), h.now, 1) {
        Ok(Progress::Yield) => false,
        Ok(Progress::Accepted(_order)) => true,
        other => panic!("{other:?}"),
    }
}

/// Takes frames, delivering their answers, until `body` is taken; its answer is returned
/// undelivered. Ticks every 100 ms for at most `max_ms`.
fn take_until(h: &mut ChargerHarness, body: &str, max_ms: u64) -> Vec<Vec<u8>> {
    let end = h.now + max_ms;
    while h.now < end {
        while let Some(chunks) = h.send_one() {
            if h.sent.last().unwrap().body == body {
                return chunks;
            }
            for c in chunks {
                h.receive(&c);
            }
        }
        h.jump(100);
        h.ch.handle_tick(h.now);
    }
    panic!("no {body} within {max_ms} ms");
}

// ---- scenarios -----------------------------------------------------------------------------

#[test]
fn scenario_unconfirmed_factory_reset() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    let from = h.sent.len();
    let err = rig
        .begin(&slots, r#"{"current_pin":"482916"}"#, h.now)
        .expect_err("no confirmation");
    assert_eq!(err, ApiError::InvalidBody);
    let ex = declared(err);
    assert_eq!(
        status_body(&ex),
        (400, r#"{"error":{"code":"invalid_body"}}"#)
    );
    h.advance(5000);
    assert_eq!(
        slots.latch(),
        Latch::Open,
        "nothing latched, nothing erased"
    );
    assert!(h.control_frames_from(from).is_empty(), "no `$FS`");
    assert_eq!(h.ch.state(h.now).settings.mode, Mode::Normal);
    // The refused body counted nothing: the same session can still reset.
    assert!(rig.begin(&slots, CONFIRMED, h.now).is_ok());
}

#[test]
fn scenario_factory_reset_during_a_charge() {
    factory_reset_during_a_charge(false);
}

/// The same scenario with the PIN hashed outside `settle`, as the firmware glue runs it (task
/// 5.7, `reset_path.rs`).
#[test]
fn scenario_factory_reset_during_a_charge_settled_and_hashed_apart() {
    factory_reset_during_a_charge(true);
}

fn factory_reset_during_a_charge(split: bool) {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    assert_eq!(h.ch.state(h.now).status, ChargeStatus::Charging);
    let from = h.sent.len();
    drive_with(&mut rig, &slots, CONFIRMED, &mut h, 250, split).expect("accepted");
    // `$FS` was sent and answered, and the controller was read asleep after it, before the
    // erase was ordered.
    let fs = h.index_of(from, "FS").expect("`$FS` sent");
    let s = h.ch.state(h.now);
    assert_eq!(s.settings.mode, Mode::Off);
    assert_eq!(h.ctl.state, 0xFE, "the controller sleeps");
    assert!(s.pause_confirmed_at_ms.unwrap() >= h.sent[fs].at_ms);
    assert_eq!(s.status, by_nova(PauseCause::ModeOff));

    // The erases run to the end. A user resume, and a mode change to Normal, are refused with
    // 503 busy at every step: no slot taken, nothing reaches the charger.
    for i in 0..50 {
        rig.run_flash_writer(&slots, h.now);
        if i == 0 {
            assert!(rig.config.is_resetting(), "the erase started");
        }
        let resume = user_command(
            &slots,
            &mut h,
            "/api/v1/commands/resume",
            Command::Resume,
            "resume_during_reset",
        );
        assert_eq!(status_body(&resume), BUSY);
        let normal = user_command(
            &slots,
            &mut h,
            "/api/v1/commands/mode",
            Command::SetMode(Mode::Normal),
            "mode_during_reset",
        );
        assert_eq!(status_body(&normal), BUSY);
        assert!(
            slots.submit(Command::Resume, h.now).is_none(),
            "refused before queueing"
        );
        assert_eq!(slots.free_count(), SLOTS, "no slot taken");
        h.advance(500);
    }
    assert!(rig.config.reset_complete());
    assert_eq!(h.count(from, "FE"), 0, "no resume frame");
    assert_eq!(h.ch.state(h.now).settings.mode, Mode::Off);
    assert_eq!(h.ctl.state, 0xFE);
}

#[test]
fn scenario_pause_not_confirmed() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    // The controller refuses every `$FS`: it keeps charging.
    for _ in 0..50 {
        h.ctl.override_next("FS", Override::Nk(""));
    }
    let mut flow = rig.begin(&slots, CONFIRMED, h.now).unwrap();
    let queued = loop {
        match flow
            .step(&mut rig.auth, &snapshot(&h), h.now, STEP_ITERATIONS)
            .unwrap()
        {
            Progress::Send(q) => break q,
            Progress::Yield => {}
            Progress::Accepted(_) => panic!("accepted before Off"),
        }
    };
    assert!(slots.run(&queued, h.now, |cmd| apply(&mut h, cmd)));
    // Collects the reply: the wait starts here.
    let t0 = h.now;
    assert!(!proven(&mut flow, &mut rig, &h));
    while h.now < t0 + PAUSE_WAIT_MS - 1 {
        h.advance(250u64.min(t0 + PAUSE_WAIT_MS - 1 - h.now));
        assert!(!proven(&mut flow, &mut rig, &h), "at {}", h.now);
    }
    assert!(h.count(0, "FS") >= 2, "`$FS` was tried");
    assert_eq!(h.ch.state(h.now).status, ChargeStatus::Charging);
    h.advance(1);
    let err = flow
        .step(&mut rig.auth, &snapshot(&h), h.now, 1)
        .expect_err("10000 ms, still charging");
    assert_eq!(err, ApiError::PauseNotConfirmed);
    let ex = declared(err);
    assert_eq!(
        status_body(&ex),
        (503, r#"{"error":{"code":"pause_not_confirmed"}}"#)
    );
    assert_eq!(slots.latch(), Latch::Open, "released on the error");
    drop(flow);
    assert!(!rig.config.is_resetting(), "nothing erased");
    assert_eq!(h.ch.state(h.now).settings.mode, Mode::Off, "Off stays");
    // Users can act again.
    let ex = user_command(
        &slots,
        &mut h,
        "/api/v1/commands/permanent-limit",
        Command::SetPermanentLimit { limit_ma: 10_000 },
        "limit_after_reset",
    );
    assert_eq!(ex.status, 200);
}

// ---- safety review S1: the proof of the pause ----------------------------------------------

/// The controller is asleep under Nova's pause and Nova's `$FE` is in flight when the reset
/// applies Off. The last reading is the 0xFE from before the `$FE`, so the status says
/// "paused, mode Off", but the controller is waking and closing its relay: no erase until the
/// `$FS` that follows is answered and the controller is read asleep after it.
#[test]
fn a_wake_in_flight_is_not_a_proof_of_pause() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    // Nova's own pause (a closed gate), then the gate reopens: the dwell ends in a `$FE`.
    h.set_installer_max(0);
    h.advance(5000);
    h.set_installer_max(32_000);
    assert_eq!(h.ctl.state, 0xFE);
    let from = h.sent.len();
    let fe_answer = take_until(&mut h, "FE", 70_000);
    // `Enable()` leaves 0x00 for 250 ms, then the relay closes.
    assert_eq!(h.ctl.state, 0x00, "woken: the relay is closing");
    let mut flow = reset_until_off(&mut rig, &slots, &mut h);
    // The trap: fresh snapshot, mode Off, status paused, all from a reading before the `$FE`.
    let s = snapshot(&h);
    assert_eq!(s.state.status, by_nova(PauseCause::ModeOff));
    assert_eq!(s.state.link, LinkStatus::Up);
    assert!(!proven(&mut flow, &mut rig, &h), "erase while waking");
    for c in fe_answer {
        h.receive(&c);
    }
    assert!(!proven(&mut flow, &mut rig, &h), "`$FE` answered");
    let fs_answer = take_until(&mut h, "FS", 5000);
    assert!(!proven(&mut flow, &mut rig, &h), "`$FS` in flight");
    for c in fs_answer {
        h.receive(&c);
    }
    let answered_at = h.now;
    let mut accepted = false;
    for _ in 0..40 {
        h.advance(250);
        if proven(&mut flow, &mut rig, &h) {
            accepted = true;
            break;
        }
    }
    assert!(accepted, "proven after the `$FS`");
    assert_eq!(h.ctl.state, 0xFE, "asleep when the erase is ordered");
    assert!(h.ch.state(h.now).pause_confirmed_at_ms.unwrap() >= answered_at);
    let fe = h.index_of(from, "FE").unwrap();
    assert!(
        h.index_of(fe, "FS").is_some(),
        "the `$FS` came after the `$FE`"
    );
    assert!(slots.erase_ordered());
}

/// State A (no vehicle) read before the reset's `$FS`: a vehicle may be plugged in at any time,
/// so "disconnected" is no proof until the controller is read asleep after its `$FS`.
#[test]
fn a_disconnected_reading_before_the_pause_is_not_a_proof() {
    let mut ctl = FakeController::idle_v9();
    ctl.at_events = true;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    assert_eq!(h.ctl.state, 0x01);
    let mut rig = Rig::new();
    let slots = Slots::new();
    let mut flow = reset_until_off(&mut rig, &slots, &mut h);
    assert_eq!(snapshot(&h).state.status, ChargeStatus::Disconnected);
    assert!(
        !proven(&mut flow, &mut rig, &h),
        "a reading from before the `$FS`"
    );
    let from = h.sent.len();
    h.pump();
    assert!(h.index_of(from, "FS").is_some());
    assert_eq!(h.ctl.state, 0xFE);
    assert!(
        proven(&mut flow, &mut rig, &h),
        "asleep, read after the `$FS` answer"
    );
}

/// A unit already Off and asleep: no new `$FS`, but the proof still needs a reading taken
/// after the reset's Off (the next status poll).
#[test]
fn a_unit_already_off_waits_for_a_reading_after_the_reset() {
    let mut h = charging(16_000);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(10_000);
    let confirmed = h.ch.state(h.now).pause_confirmed_at_ms.expect("asleep");
    let mut rig = Rig::new();
    let slots = Slots::new();
    let from = h.sent.len();
    h.jump(10);
    let mut flow = reset_until_off(&mut rig, &slots, &mut h);
    assert!(confirmed < h.now);
    assert!(
        !proven(&mut flow, &mut rig, &h),
        "the reading predates the reset"
    );
    let mut accepted = false;
    for _ in 0..40 {
        h.advance(250);
        if proven(&mut flow, &mut rig, &h) {
            accepted = true;
            break;
        }
    }
    assert!(accepted, "the next status poll proves it");
    assert_eq!(h.count(from, "FE"), 0);
}

/// The link down counts: nothing can be sent, and Nova restarts with a closed gate.
#[test]
fn a_link_down_counts_as_stopped() {
    let mut h = charging(16_000);
    h.ctl.mute = true;
    h.advance_until(30_000, |h| h.health() == rapi::link::Health::Down);
    let mut rig = Rig::new();
    let slots = Slots::new();
    let mut flow = reset_until_off(&mut rig, &slots, &mut h);
    assert_eq!(snapshot(&h).state.link, LinkStatus::Down);
    assert!(proven(&mut flow, &mut rig, &h));
}

/// The freshness rules on a real proven state: a snapshot read before Off was applied, one too
/// old when served, mode not Off, or a proof older than Off is refused.
#[test]
fn only_a_fresh_snapshot_after_off_proves_the_pause() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    let mut flow = reset_until_off(&mut rig, &slots, &mut h);
    let t0 = h.now;
    h.pump();
    h.advance(100);
    let base = snapshot(&h);
    let proof = base.state.pause_confirmed_at_ms.expect("proven");
    assert!(proof >= t0);
    let now = h.now;
    let mut try_with = |edit: &dyn Fn(&mut Snapshot), at: u64| {
        let mut s = base;
        edit(&mut s);
        flow.step(&mut rig.auth, &s, at, 1)
    };
    type Edit = Box<dyn Fn(&mut Snapshot)>;
    let cases: [(&str, Edit, u64); 5] = [
        (
            "read before Off",
            Box::new(move |s| s.read_at_ms = t0 - 1),
            now,
        ),
        ("stale when served", Box::new(|_| {}), now + 1001),
        (
            "mode normal",
            Box::new(|s| s.state.settings.mode = Mode::Normal),
            now,
        ),
        (
            "proof before Off",
            Box::new(move |s| s.state.pause_confirmed_at_ms = Some(t0 - 1)),
            now,
        ),
        (
            "resuming",
            Box::new(|s| {
                s.state.status = ChargeStatus::Paused {
                    cause: PauseCause::Resuming,
                }
            }),
            now,
        ),
    ];
    for (name, edit, at) in cases {
        let r = try_with(&*edit, at);
        assert!(matches!(r, Ok(Progress::Yield)), "{name}: {r:?}");
    }
    let r = try_with(&|_| {}, now);
    assert!(matches!(r, Ok(Progress::Accepted(_))), "{r:?}");
}

// ---- safety review S2 and code review C2: the latch -----------------------------------------

/// A command that passed the queue before the reset latched is never applied after it.
#[test]
fn a_command_queued_before_the_latch_is_dropped_unapplied() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    let before = h.ch.state(h.now);
    let (pending, queued) = slots
        .submit(Command::SetPermanentLimit { limit_ma: 10_000 }, h.now)
        .expect("queued before the reset");
    let mut flow = reset_until_off(&mut rig, &slots, &mut h);
    // The loop reaches the earlier entry after the reset's Off: refused, slot freed.
    assert!(!slots.run(&queued, h.now, |_| unreachable!("applied under the latch")));
    assert_eq!(slots.free_count(), SLOTS);
    assert!(pending.is_done());
    let ex = exchange(|buf| render_outcome(pending.finish(), buf));
    assert_declared("POST", "/api/v1/commands/permanent-limit", &ex);
    assert_eq!(status_body(&ex), BUSY);
    assert_eq!(
        h.ch.state(h.now).settings.permanent_ma,
        before.settings.permanent_ma
    );
    h.pump();
    assert!(proven(&mut flow, &mut rig, &h));
}

/// During the pause too, a resume is refused before anything reaches the charger.
#[test]
fn a_user_resume_during_the_pause_is_busy() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    let from = h.sent.len();
    let mut flow = reset_until_off(&mut rig, &slots, &mut h);
    for (path, cmd) in [
        ("/api/v1/commands/resume", Command::Resume),
        ("/api/v1/commands/mode", Command::SetMode(Mode::Normal)),
    ] {
        let ex = user_command(&slots, &mut h, path, cmd, "command_during_reset");
        assert_eq!(status_body(&ex), BUSY);
    }
    assert_eq!(slots.free_count(), SLOTS, "no slot taken");
    h.pump();
    assert!(proven(&mut flow, &mut rig, &h));
    h.advance(120_000);
    assert_eq!(h.count(from, "FE"), 0);
}

#[test]
fn a_second_reset_is_busy_and_counts_nothing() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    let flow = reset_until_off(&mut rig, &slots, &mut h);
    // While the first pauses, and after it erased: 503 before any hash, nothing counted.
    let err = rig.begin(&slots, WRONG, h.now).expect_err("busy");
    assert_eq!(err, ApiError::Busy);
    assert_eq!(status_body(&declared(err)), BUSY);
    drop(flow);
    assert_eq!(slots.latch(), Latch::Open);
    drive(&mut rig, &slots, CONFIRMED, &mut h, 250).expect("accepted");
    for _ in 0..5 {
        assert_eq!(rig.begin(&slots, WRONG, h.now).unwrap_err(), ApiError::Busy);
    }
    assert!(
        slots.erase_ordered(),
        "the first reset still owns the latch"
    );
    // Five busy wrong PINs counted nothing: without the latch (after the restart, say) the
    // lockout admits the next check.
    let open = Slots::new();
    assert!(rig.begin(&open, CONFIRMED, h.now).is_ok());
}

#[test]
fn a_dropped_reset_releases_the_latch_in_every_phase() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    // While its Off is queued.
    {
        let mut flow = rig.begin(&slots, CONFIRMED, h.now).unwrap();
        loop {
            if let Progress::Send(_) = flow
                .step(&mut rig.auth, &snapshot(&h), h.now, STEP_ITERATIONS)
                .unwrap()
            {
                break;
            }
        }
        assert_eq!(slots.latch(), Latch::Pausing);
    } // the client went away
    assert_eq!(slots.latch(), Latch::Open);
    assert_eq!(slots.free_count(), SLOTS);
    // While it waits for the proof.
    let flow = reset_until_off(&mut rig, &slots, &mut h);
    assert_eq!(slots.latch(), Latch::Pausing);
    drop(flow);
    assert_eq!(slots.latch(), Latch::Open);
    assert!(!slots.erase_ordered());
}

// ---- safety review S3: the erase order -------------------------------------------------------

/// The client goes away while the 202 is written: the erase is ordered just the same, so the
/// latch cannot stay held without an erase that ends in a restart.
#[test]
fn a_cancelled_202_still_orders_the_erase() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    let mut flow = reset_until_off(&mut rig, &slots, &mut h);
    h.pump();
    let order = match flow.step(&mut rig.auth, &snapshot(&h), h.now, 1) {
        Ok(Progress::Accepted(order)) => order,
        other => panic!("{other:?}"),
    };
    drop(flow);
    assert_eq!(slots.latch(), Latch::EraseAccepted);
    let header = rig.header.clone();
    // A restart is accepted from here: every prefix of the erase is safe.
    assert_eq!(rig.restart(&slots, Some(&header), h.now).status, 202);
    drop(order); // the handler future is cancelled mid-write
    assert!(slots.erase_ordered());
    rig.run_flash_writer(&slots, h.now);
    assert!(rig.config.is_resetting());
}

// ---- refusals --------------------------------------------------------------------------------

#[test]
fn a_wrong_current_pin_is_401_and_counts_toward_the_lockout() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    for _ in 0..5 {
        let err = drive(&mut rig, &slots, WRONG, &mut h, 250).expect_err("wrong pin");
        assert_eq!(err, ApiError::WrongPin);
        let ex = declared(err);
        assert_eq!(status_body(&ex), (401, r#"{"error":{"code":"wrong_pin"}}"#));
        assert_eq!(slots.latch(), Latch::Open);
    }
    // The fifth failure locks every PIN check, the right PIN included, with no hash run.
    let err = rig.begin(&slots, CONFIRMED, h.now).expect_err("locked");
    assert!(matches!(err, ApiError::LockedOut { .. }), "{err:?}");
    let ex = declared(err);
    assert_eq!(ex.status, 429);
    assert!(ex.retry_after_s.is_some());
    assert_eq!(slots.latch(), Latch::Open);
    assert_eq!(h.ch.state(h.now).settings.mode, Mode::Normal, "no Off");
}

/// D4 order: 409 (PIN state), 401, 429, the body (400), then 503 `busy`.
#[test]
fn refusals_follow_the_installer_order() {
    let now = 0;
    let slots = Slots::new();
    let refusal = |rig: &mut Rig, body: &str, header: Option<&[u8]>| {
        let err = rig
            .begin_as(&slots, body, header, now)
            .expect_err("refused");
        declared(err);
        err
    };
    // 409 before 401 and the body.
    assert_eq!(
        refusal(&mut Rig::unclaimed(), "{", None),
        ApiError::PinNotSet
    );
    assert_eq!(
        refusal(&mut Rig::lost_credentials(), "{", None),
        ApiError::RecoveryRequired
    );
    let mut rig = Rig::new();
    let header = rig.header.clone();
    // 401 before the body.
    assert_eq!(refusal(&mut rig, "{", None), ApiError::Unauthorized);
    // A PIN change in flight: 429 before the body is read (a malformed body is not a 400).
    let change = format!(r#"{{"new_pin":"135790","current_pin":"{PIN}"}}"#);
    let mut req = request("POST", "/api/v1/auth/pin", &change);
    req.authorization = Some(&header);
    let Call::SetPin(g) = dispatch(&POLICY, &req).unwrap() else {
        panic!()
    };
    rig.auth
        .set_pin(g, Some(&header), now, [3; 16], 1000)
        .unwrap();
    assert_eq!(
        refusal(&mut rig, "{", Some(&header)),
        ApiError::LockedOut { retry_after_s: 1 }
    );
    // 401 before 429.
    assert_eq!(refusal(&mut rig, CONFIRMED, None), ApiError::Unauthorized);
    rig.finish_pin_write();

    // Locked out after five wrong PINs: still 401 without a token, 429 with one.
    let mut rig = Rig::new();
    let header = rig.header.clone();
    let snap = snapshot(&charging(16_000));
    for _ in 0..5 {
        let mut flow = rig.begin(&slots, WRONG, now).unwrap();
        while flow
            .step(&mut rig.auth, &snap, now, STEP_ITERATIONS)
            .is_ok()
        {}
    }
    assert_eq!(refusal(&mut rig, "{", None), ApiError::Unauthorized);
    assert!(matches!(
        refusal(&mut rig, "{", Some(&header)),
        ApiError::LockedOut { .. }
    ));

    // The body before 503 busy, 503 last.
    let mut rig = Rig::new();
    let mut h = charging(16_000);
    let flow = reset_until_off(&mut rig, &slots, &mut h);
    let header = rig.header.clone();
    let mut at = |body: &str| {
        rig.begin_as(&slots, body, Some(&header), h.now)
            .expect_err("refused")
    };
    assert_eq!(declared(at("{")).status, 400);
    assert_eq!(declared(at(CONFIRMED)).status, 503);
    drop(flow);
}

#[test]
fn restart_needs_a_session_and_waits_out_the_pause_only() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    let header = rig.header.clone();
    assert_eq!(rig.restart(&slots, None, h.now).status, 401);
    assert_eq!(
        status_body(&rig.restart(&slots, Some(&header), h.now)),
        (202, "{}")
    );
    // While a factory reset pauses the charger: 503, a restart would abandon it half-way.
    let flow = reset_until_off(&mut rig, &slots, &mut h);
    assert_eq!(
        status_body(&rig.restart(&slots, Some(&header), h.now)),
        BUSY
    );
    drop(flow);
    // During the erase, stalled or not: allowed (every prefix is safe, `m1-config` D8).
    drive(&mut rig, &slots, CONFIRMED, &mut h, 250).expect("accepted");
    rig.run_flash_writer(&slots, h.now);
    assert!(rig.config.is_resetting());
    assert_eq!(rig.restart(&slots, Some(&header), h.now).status, 202);
}

#[test]
fn a_stalled_charger_loop_aborts_the_reset_without_applying_off_later() {
    let h = charging(16_000);
    let mut rig = Rig::new();
    let slots = Slots::new();
    let mut flow = rig.begin(&slots, CONFIRMED, h.now).unwrap();
    let queued = loop {
        if let Progress::Send(q) = flow
            .step(&mut rig.auth, &snapshot(&h), h.now, STEP_ITERATIONS)
            .unwrap()
        {
            break q;
        }
    };
    // The loop never answers: past the deadline the reset ends (504), nothing is erased.
    let late = queued.deadline_ms + 1;
    let err = flow
        .step(&mut rig.auth, &snapshot(&h), late, 1)
        .expect_err("no reply");
    assert_eq!(err, ApiError::OutcomeUnknown);
    let ex = declared(err);
    assert_eq!(
        status_body(&ex),
        (504, r#"{"error":{"code":"outcome_unknown"}}"#)
    );
    assert_eq!(slots.latch(), Latch::Open);
    drop(flow);
    assert!(!slots.run(&queued, late, |_| unreachable!("withdrawn")));
    assert_eq!(h.ch.state(h.now).settings.mode, Mode::Normal);
}

/// Task 5.7 (6.2 carry-over, safety review): the restart's wait on a factory reset, every case.
#[test]
fn a_restart_waits_for_a_running_reset_unless_it_stalled() {
    use api::reset::restart_waits_for_reset as waits;
    for complete in [false, true] {
        for stalled in [false, true] {
            assert!(
                !waits(Latch::Open, complete, stalled),
                "no reset: never waits"
            );
            assert!(
                waits(Latch::Pausing, complete, stalled),
                "a reset pausing the charger is never cut"
            );
            for latch in [Latch::EraseAccepted, Latch::Erasing] {
                assert_eq!(
                    waits(latch, complete, stalled),
                    !complete && !stalled,
                    "{latch:?} complete={complete} stalled={stalled}"
                );
            }
        }
    }
    // The way out of a stalled erase (m1-api-v1 D3).
    assert!(!waits(Latch::Erasing, false, true));
    assert!(waits(Latch::Erasing, false, false));
}

/// Safety review of 6.1/6.2: a hold ends 60 s after it began, whatever the reset does; a clock
/// that went back never ends it early.
#[test]
fn a_restart_hold_expires_after_60_s() {
    use api::reset::{restart_hold_expired as expired, RESTART_HOLD_MAX_MS};
    assert_eq!(RESTART_HOLD_MAX_MS, 60_000);
    assert!(!expired(1000, 1000));
    assert!(!expired(1000, 60_999));
    assert!(expired(1000, 61_000));
    assert!(expired(0, u64::MAX));
    assert!(!expired(5000, 4000));
}

/// Runs every configuration step due at `now_ms`, each `Op` succeeding.
fn store_due(config: &mut ConfigManager, now_ms: u64) {
    while let Some(step) = config.poll_write(now_ms) {
        if let Step::Run(op) = step {
            config.done(now_ms, op.key(), OpResult::unlatched(true));
        }
    }
}

/// Nightly regression (L2 `test_ota_timing`, offset 120 ms): an Off run and answered 200 after
/// the snapshot the `config` task last observed (here: during the restart's log flush) holds the
/// restart at its last check until it is stored, though `CONFIG_OBSERVED_AT` already satisfied
/// the wait and the manager had nothing due.
#[test]
fn scenario_off_answered_during_the_restart_flush_is_stored_first() {
    use api::reset::restart_waits_for_user_write as waits;
    let mut config = ConfigManager::load(&[], [1, 2, 3]);
    let normal = config.boot_settings();
    assert_eq!(normal.mode, Mode::Normal);
    config.observe_user(0, &normal, None, false);
    store_due(&mut config, 0);
    // The restart settled on the `config` task's observation of a Normal snapshot.
    assert!(!config.user_write_due(100));
    assert!(!waits(&mut config, Some((&normal, None, false)), 100));
    // Core 1 runs the Off, publishes, the handler answers 200; the `config` task has not run yet.
    let off = UserSettings {
        mode: Mode::Off,
        ..normal
    };
    assert!(!config.user_write_due(120), "unseen by the manager");
    assert!(
        waits(&mut config, Some((&off, None, false)), 120),
        "the last check sees it"
    );
    // The `config` task observes the same snapshot again and starts the store: still held.
    config.observe_user(121, &off, None, false);
    let Some(Step::Run(op)) = config.poll_write(121) else {
        panic!("the Off is due at once")
    };
    assert!(
        waits(&mut config, Some((&off, None, false)), 130),
        "store in flight"
    );
    config.done(140, op.key(), OpResult::unlatched(true));
    assert!(
        !waits(&mut config, Some((&off, None, false)), 150),
        "stored: the restart may go"
    );
}

/// The last check without a published snapshot, and a limit-only change: without
/// `restart_allows_user_write`, only an urgent write holds the restart.
#[test]
fn a_restart_waits_only_for_a_due_user_write() {
    use api::reset::restart_waits_for_user_write as waits;
    let mut config = ConfigManager::load(&[], [1, 2, 3]);
    let normal = config.boot_settings();
    config.observe_user(0, &normal, None, false);
    store_due(&mut config, 0);
    assert!(!waits(&mut config, None, 10));
    let lower = UserSettings {
        permanent_ma: normal.permanent_ma - 1000,
        ..normal
    };
    assert!(!waits(&mut config, Some((&lower, None, false)), 20));
    // "Restart right after a start": a start is waited for.
    assert!(waits(&mut config, Some((&lower, None, true)), 30));
}

/// Safety review of the restart fix: the decision after the log flush. Settled before the flush,
/// then an Off answered during it: no reset until it is stored. A hold wins over everything. A
/// wait that gave up at its bound resets without checking again.
#[test]
fn the_restart_after_its_log_flush_resets_only_when_still_settled() {
    use api::reset::{after_log_flush, restart_waits_for_user_write as waits, AfterFlush};
    let mut config = ConfigManager::load(&[], [1, 2, 3]);
    let normal = config.boot_settings();
    config.observe_user(0, &normal, None, false);
    store_due(&mut config, 0);
    let off = UserSettings {
        mode: Mode::Off,
        ..normal
    };
    // Settled before the flush; core 1 published the Off during it.
    assert_eq!(
        after_log_flush(false, false, || !waits(
            &mut config,
            Some((&off, None, false)),
            60
        )),
        AfterFlush::Unsettled
    );
    assert_eq!(
        after_log_flush(false, false, || !waits(
            &mut config,
            Some((&off, None, false)),
            70
        )),
        AfterFlush::Unsettled,
        "still due"
    );
    store_due(&mut config, 80);
    assert_eq!(
        after_log_flush(false, false, || !waits(
            &mut config,
            Some((&off, None, false)),
            90
        )),
        AfterFlush::Reset
    );
    assert_eq!(after_log_flush(true, false, || true), AfterFlush::Held);
    assert_eq!(after_log_flush(true, true, || true), AfterFlush::Held);
    assert_eq!(
        after_log_flush(false, true, || unreachable!("no check past the bound")),
        AfterFlush::Reset
    );
}

/// `m1-setup-network` task 3.7: the firmware restart's wait (`api::reset::SettleWait`, the same
/// value `restart.rs` drives), with nothing holding the restart. The Off observed at `t_req` is
/// stored by one flash operation that ends at `stored_at` (`None`: never). Returns when the wait
/// ends, whether it gave up, and whether the store was done by then.
fn restart_with_an_off_store(
    kind: api::reset::RestartKind,
    stored_at: Option<u64>,
) -> (u64, bool, bool) {
    use api::reset::{restart_waits_for_user_write as waits, SettleCheck, SettleWait};
    let t_req = 1_000;
    let mut config = ConfigManager::load(&[], [1, 2, 3]);
    let normal = config.boot_settings();
    config.observe_user(0, &normal, None, false);
    store_due(&mut config, 0);
    // A user's Off, answered just before the request; its store starts at once and is slow.
    let off = UserSettings {
        mode: Mode::Off,
        ..normal
    };
    config.observe_user(t_req, &off, None, false);
    let Some(Step::Run(op)) = config.poll_write(t_req) else {
        panic!("the Off is due at once")
    };
    let mut wait = SettleWait::new(kind, t_req);
    let mut now = t_req;
    let mut stored = false;
    loop {
        if !stored && stored_at.is_some_and(|t| now >= t) {
            config.done(now, op.key(), OpResult::unlatched(true));
            stored = true;
        }
        match wait.check(now, false, || {
            !waits(&mut config, Some((&off, None, false)), now)
        }) {
            SettleCheck::Settled => return (now, false, stored),
            SettleCheck::GaveUp => return (now, true, stored),
            SettleCheck::CheckAgainIn(ms) => {
                assert_eq!(ms, kind.check_every_ms());
                now += ms;
            }
        }
    }
}

/// `m1-setup-network` task 3.7 (I18, safety review 0.9 S1): a degraded Off store of 5000 ms holds
/// the unattended restart until it is done, checked again every second.
#[test]
fn an_unattended_restart_waits_for_a_degraded_off_store() {
    use api::reset::{RestartKind, UNATTENDED_RESTART_CHECK_MS};
    let (reset_at, gave_up, stored) =
        restart_with_an_off_store(RestartKind::Unattended, Some(6_000));
    assert!(stored, "the Off reached flash before the restart");
    assert!(!gave_up);
    assert_eq!(reset_at, 6_000);
    assert_eq!(
        RestartKind::Unattended.check_every_ms(),
        UNATTENDED_RESTART_CHECK_MS
    );
    assert_eq!(UNATTENDED_RESTART_CHECK_MS, 1_000);
}

/// Task 3.7: a store still pending after 60 s is cut, as a power cut would.
#[test]
fn an_unattended_restart_cuts_a_store_still_pending_at_60_s() {
    use api::reset::{RestartKind, UNATTENDED_RESTART_WAIT_MS};
    let (reset_at, gave_up, stored) = restart_with_an_off_store(RestartKind::Unattended, None);
    assert!(!stored && gave_up);
    assert_eq!(UNATTENDED_RESTART_WAIT_MS, 60_000);
    assert_eq!(reset_at, 1_000 + UNATTENDED_RESTART_WAIT_MS);
    // A store that ends just inside the bound is still waited for.
    let (reset_at, gave_up, stored) =
        restart_with_an_off_store(RestartKind::Unattended, Some(60_000));
    assert!(stored && !gave_up);
    assert_eq!(reset_at, 60_000);
    // At the bound itself, a settled configuration wins.
    let (reset_at, gave_up, stored) = restart_with_an_off_store(
        RestartKind::Unattended,
        Some(1_000 + UNATTENDED_RESTART_WAIT_MS),
    );
    assert!(stored && !gave_up);
    assert_eq!(reset_at, 1_000 + UNATTENDED_RESTART_WAIT_MS);
}

/// `m4-restart-waits` D1: the restart a user asks for waits for a slow store then a degraded Off
/// store, and gives up after 10 s, checked every 10 ms.
#[test]
fn a_requested_restart_waits_10_s_for_an_off_store() {
    use api::reset::{RestartKind, RESTART_WAIT_MS};
    assert_eq!(RESTART_WAIT_MS, 10_000);
    assert_eq!(RestartKind::Requested.wait_ms(), RESTART_WAIT_MS);
    assert_eq!(RestartKind::Requested.check_every_ms(), 10);
    let (reset_at, gave_up, stored) =
        restart_with_an_off_store(RestartKind::Requested, Some(1_000 + 3_300 + 5_000));
    assert!(
        stored && !gave_up,
        "an Off at its bound behind a slow store"
    );
    assert_eq!(reset_at, 9_300);
    let (reset_at, gave_up, stored) = restart_with_an_off_store(RestartKind::Requested, None);
    assert!(
        !stored && gave_up,
        "failed storage does not prevent a restart"
    );
    assert_eq!(reset_at, 1_000 + RESTART_WAIT_MS);
    let (reset_at, gave_up, stored) =
        restart_with_an_off_store(RestartKind::Requested, Some(1_500));
    assert!(stored && !gave_up);
    assert_eq!(reset_at, 1_500);
}

/// Task 3.7: a hold (factory reset or image mark) starts the bound again from its end, for either
/// kind, and the settle conditions are not asked while it holds.
#[test]
fn a_hold_restarts_the_restart_bound() {
    use api::reset::{RestartKind, SettleCheck, SettleWait};
    for kind in [RestartKind::Requested, RestartKind::Unattended] {
        let mut wait = SettleWait::new(kind, 0);
        let held_at = kind.wait_ms() - 1;
        assert_eq!(
            wait.check(held_at, true, || panic!("not asked while held")),
            SettleCheck::CheckAgainIn(kind.check_every_ms())
        );
        assert_eq!(
            wait.check(kind.wait_ms(), false, || false),
            SettleCheck::CheckAgainIn(kind.check_every_ms()),
            "the bound moved to the hold"
        );
        assert_eq!(
            wait.check(held_at + kind.wait_ms() - 1, false, || false),
            SettleCheck::CheckAgainIn(kind.check_every_ms())
        );
        assert_eq!(
            wait.check(held_at + kind.wait_ms(), false, || false),
            SettleCheck::GaveUp
        );
        assert_eq!(wait.kind(), kind);
    }
}

// ---- the restart's meter flush, condition (5) (m2-phases-energy-meter D5, task 5.2) ----

/// A marked unit whose meter counted energy since boot (not saved), every other record stored.
fn unit_with_unsaved_energy() -> ConfigManager {
    use evse_core::charger::EnergyCounters;
    let mut config = ConfigManager::load(&[], [1, 2, 3]);
    let normal = config.boot_settings();
    config.observe_user(0, &normal, None, false);
    store_due(&mut config, 0);
    config.image_confirmed();
    store_due(&mut config, 0);
    let counters = EnergyCounters {
        energy_nj: 10_000_000_000_000,
        charge_ms: 10,
        ..EnergyCounters::default()
    };
    let _ = config.observe_energy(10, 10, &counters, None);
    assert!(config.energy_save_pending(), "the meter is dirty");
    config
}

fn flush_inputs(remaining_ms: u64) -> api::reset::FlushInputs {
    api::reset::FlushInputs {
        remaining_ms,
        read_only: false,
        others_clear: true,
    }
}

/// The next operation due, which must be the meter's.
fn energy_store_starts(config: &mut ConfigManager, now_ms: u64) -> config::Op {
    match config.poll_write(now_ms) {
        Some(Step::Run(op)) if op.key() == RecordKey::Energy => op,
        other => panic!("the meter store is due, got {other:?}"),
    }
}

/// D5: the flush is asked once; the restart waits for one meter store attempt started after the
/// request, and a failed attempt ends the wait as a stored one does (one attempt only).
#[test]
fn scenario_restart_flushes_the_meter_with_one_attempt() {
    use api::reset::EnergyFlush;
    for ok in [true, false] {
        let mut config = unit_with_unsaved_energy();
        let t_req = 1_000;
        let mut flush = EnergyFlush::default();
        assert!(flush.holds(&mut config, t_req, flush_inputs(10_000)));
        assert_eq!(flush, EnergyFlush::Asked);
        let op = energy_store_starts(&mut config, t_req + 5);
        assert!(
            flush.holds(&mut config, t_req, flush_inputs(1_000)),
            "in flight"
        );
        config.done(t_req + 600, op.key(), OpResult::unlatched(ok));
        assert!(
            !flush.holds(&mut config, t_req, flush_inputs(400)),
            "ok = {ok}"
        );
        assert_eq!(flush, EnergyFlush::Asked);
    }
}

/// D5: a meter store already in flight at the request does not serve the flush when energy was
/// counted after it started: the restart waits for the next attempt.
#[test]
fn a_meter_store_started_before_the_request_does_not_serve_the_flush() {
    use api::reset::EnergyFlush;
    use evse_core::charger::EnergyCounters;
    let mut config = unit_with_unsaved_energy();
    assert!(config.flush_energy(20));
    let early = energy_store_starts(&mut config, 20);
    let more = EnergyCounters {
        energy_nj: 20_000_000_000_000,
        charge_ms: 30,
        ..EnergyCounters::default()
    };
    let _ = config.observe_energy(30, 30, &more, None);
    let t_req = 40;
    let mut flush = EnergyFlush::default();
    assert!(flush.holds(&mut config, t_req, flush_inputs(10_000)));
    config.done(600, early.key(), OpResult::unlatched(true));
    assert!(
        flush.holds(&mut config, t_req, flush_inputs(9_400)),
        "the attempt started before the request"
    );
    let op = energy_store_starts(&mut config, 600);
    config.done(1_200, op.key(), OpResult::unlatched(true));
    assert!(!flush.holds(&mut config, t_req, flush_inputs(800)));
}

/// D5: no flush, and nothing waited for, on read-only storage, with less than 5000 ms of the
/// bound left, before the image mark, or with nothing to save.
#[test]
fn the_restart_flush_is_skipped_when_a_gate_fails() {
    use api::reset::{EnergyFlush, FlushInputs, RESTART_WRITE_MIN_LEFT_MS};
    assert_eq!(RESTART_WRITE_MIN_LEFT_MS, 5_000);
    let gates = [
        FlushInputs {
            read_only: true,
            ..flush_inputs(10_000)
        },
        flush_inputs(4_999),
    ];
    for inputs in gates {
        let mut config = unit_with_unsaved_energy();
        let mut flush = EnergyFlush::default();
        assert!(!flush.holds(&mut config, 1_000, inputs), "{inputs:?}");
        assert_eq!(flush, EnergyFlush::Skipped);
        assert!(
            config.poll_write(1_000).is_none(),
            "no meter store made due"
        );
    }
    // At the limit, the flush is asked.
    let mut config = unit_with_unsaved_energy();
    let mut flush = EnergyFlush::default();
    assert!(flush.holds(&mut config, 1_000, flush_inputs(5_000)));
    // Before the image mark, `flush_energy` refuses.
    let mut config = ConfigManager::load(&[], [1, 2, 3]);
    let normal = config.boot_settings();
    config.observe_user(0, &normal, None, false);
    store_due(&mut config, 0);
    let mut flush = EnergyFlush::default();
    assert!(!flush.holds(&mut config, 1_000, flush_inputs(10_000)));
    assert_eq!(flush, EnergyFlush::Skipped);
    // Nothing to save.
    let mut config = unit_with_unsaved_energy();
    store_due(&mut config, 10);
    assert!(config.flush_energy(20));
    let op = energy_store_starts(&mut config, 20);
    config.done(30, op.key(), OpResult::unlatched(true));
    assert!(!config.energy_save_pending());
    let mut flush = EnergyFlush::default();
    assert!(!flush.holds(&mut config, 1_000, flush_inputs(10_000)));
    assert_eq!(flush, EnergyFlush::Skipped);
}

/// D5: a user write pending (here an Off just observed) defers the flush; once it is stored the
/// flush is asked if enough of the bound is left, else skipped.
#[test]
fn a_pending_user_write_defers_the_restart_flush() {
    use api::reset::EnergyFlush;
    for (left_after_off, asked) in [(5_000, true), (4_999, false)] {
        let mut config = unit_with_unsaved_energy();
        let off = UserSettings {
            mode: Mode::Off,
            ..config.boot_settings()
        };
        config.observe_user(1_000, &off, None, false);
        let mut flush = EnergyFlush::default();
        assert!(!flush.holds(&mut config, 1_000, flush_inputs(10_000)));
        assert_eq!(flush, EnergyFlush::Undecided);
        let Some(Step::Run(op)) = config.poll_write(1_000) else {
            panic!("the Off goes first")
        };
        assert_eq!(op.key(), RecordKey::User);
        assert!(!flush.holds(&mut config, 1_000, flush_inputs(9_800)));
        assert_eq!(flush, EnergyFlush::Undecided, "in flight");
        config.done(1_600, op.key(), OpResult::unlatched(true));
        assert_eq!(
            flush.holds(&mut config, 1_000, flush_inputs(left_after_off)),
            asked
        );
        let expected = if asked {
            EnergyFlush::Asked
        } else {
            EnergyFlush::Skipped
        };
        assert_eq!(flush, expected);
    }
}

#[test]
fn settle_wait_reports_the_time_left_in_its_bound() {
    use api::reset::{RestartKind, SettleWait};
    let mut wait = SettleWait::new(RestartKind::Requested, 1_000);
    assert_eq!(wait.remaining_ms(1_000), 10_000);
    assert_eq!(wait.remaining_ms(10_600), 400);
    assert_eq!(wait.remaining_ms(13_000), 0);
    let _ = wait.check(2_500, true, || false);
    assert_eq!(wait.remaining_ms(2_500), 10_000, "a hold moves the bound");
}

/// `m2-ota-not-while-charging` task 4.3 (design D7, A30, I12): the restart is patient once the
/// update has switched, whoever asked for it, at its wake and at any later check.
#[test]
fn restart_kind_is_patient_once_the_update_has_switched() {
    use api::reset::{restart_kind, RestartKind};
    assert_eq!(restart_kind(false, false), RestartKind::Requested);
    assert_eq!(restart_kind(true, false), RestartKind::Unattended);
    assert_eq!(restart_kind(false, true), RestartKind::Unattended);
    assert_eq!(restart_kind(true, true), RestartKind::Unattended);
}

#[test]
fn a_switch_seen_at_a_later_check_makes_the_wait_patient_from_its_own_start() {
    use api::reset::{RestartKind, SettleCheck, SettleWait, UNATTENDED_RESTART_WAIT_MS};
    let mut wait = SettleWait::new(RestartKind::Requested, 1_000);
    // Not switched: the short bound gives up at 11000 ms.
    wait.patient_once_switched(false);
    assert_eq!(wait.remaining_ms(1_000), 10_000);
    // Switched at the second check: the bound is the patient one, from the request.
    wait.patient_once_switched(true);
    assert_eq!(wait.kind(), RestartKind::Unattended);
    assert_eq!(wait.remaining_ms(1_000), UNATTENDED_RESTART_WAIT_MS);
    assert_eq!(
        wait.check(11_500, false, || false),
        SettleCheck::CheckAgainIn(RestartKind::Unattended.check_every_ms()),
        "not given up at the short bound"
    );
    // A hold restarts the bound from its end, with the patient kind.
    let _ = wait.check(12_000, true, || false);
    assert_eq!(wait.remaining_ms(12_000), UNATTENDED_RESTART_WAIT_MS);
    // Never back to the short wait.
    wait.patient_once_switched(false);
    assert_eq!(wait.kind(), RestartKind::Unattended);
    assert_eq!(
        wait.check(12_000 + UNATTENDED_RESTART_WAIT_MS, false, || false),
        SettleCheck::GaveUp
    );
}

/// Review of group 3, point 3 (I12): the wait gave up just before the log flush, the switch
/// completed during the flush. The restart must not reset without a check: the wait is patient
/// now, so the last decision is not "gave up" and the conditions are checked again.
#[test]
fn a_switch_during_the_log_flush_makes_the_last_check_run() {
    use api::reset::{after_log_flush, AfterFlush, RestartKind, SettleCheck, SettleWait};
    let mut wait = SettleWait::new(RestartKind::Requested, 1_000);
    assert_eq!(wait.check(11_000, false, || false), SettleCheck::GaveUp);
    // After the 50 ms flush: the switch is seen, the bound is the patient one.
    let now = 11_050;
    wait.patient_once_switched(true);
    let remaining = wait.remaining_ms(now);
    assert!(remaining > 0);
    let gave_up = remaining == 0;
    assert_eq!(
        after_log_flush(false, gave_up, || false),
        AfterFlush::Unsettled,
        "not reset without a check"
    );
    // Without the switch the bound is still passed: the reset follows, as on a power cut.
    let mut wait = SettleWait::new(RestartKind::Requested, 1_000);
    assert_eq!(wait.check(11_000, false, || false), SettleCheck::GaveUp);
    wait.patient_once_switched(false);
    assert_eq!(wait.remaining_ms(now), 0);
    assert_eq!(after_log_flush(false, true, || false), AfterFlush::Reset);
}

#[test]
fn a_switch_after_a_hold_keeps_the_start_of_the_hold() {
    use api::reset::{RestartKind, SettleWait, UNATTENDED_RESTART_WAIT_MS};
    let mut wait = SettleWait::new(RestartKind::Requested, 1_000);
    let _ = wait.check(1_500, true, || false);
    wait.patient_once_switched(true);
    assert_eq!(wait.remaining_ms(1_500), UNATTENDED_RESTART_WAIT_MS);
}

/// Review of group 5, point 1: a factory reset after the flush was asked drops the flush
/// (`energy_job_dropped`) and leaves the meter dirty; (5) no longer holds the restart, so it does
/// not wait out its bound.
#[test]
fn a_factory_reset_after_the_flush_releases_condition_5() {
    use api::reset::EnergyFlush;
    let mut config = unit_with_unsaved_energy();
    let t_req = 1_000;
    let mut flush = EnergyFlush::default();
    assert!(flush.holds(&mut config, t_req, flush_inputs(10_000)));
    config.factory_reset(t_req + 10);
    assert!(config.energy_save_pending(), "the meter stays dirty");
    assert!(!flush.holds(&mut config, t_req, flush_inputs(1_900)));
}

/// Review of group 5, point 2: the flush is decided only at a check where the other conditions
/// are clear (every command published, no operation in flight), so an Off that only a snapshot
/// not yet published holds is observed first and stored ahead of the meter.
#[test]
fn the_restart_flush_waits_for_the_other_conditions_to_clear() {
    use api::reset::{EnergyFlush, FlushInputs};
    let mut config = unit_with_unsaved_energy();
    let t_req = 1_000;
    let mut flush = EnergyFlush::default();
    let unclear = FlushInputs {
        others_clear: false,
        ..flush_inputs(10_000)
    };
    assert!(!flush.holds(&mut config, t_req, unclear));
    assert_eq!(flush, EnergyFlush::Undecided);
    assert!(
        config.poll_write(t_req).is_none(),
        "no meter store made due"
    );
    // The publish shows the Off: it is pending, so the flush waits for it.
    let off = UserSettings {
        mode: Mode::Off,
        ..config.boot_settings()
    };
    config.observe_user(t_req + 5, &off, None, false);
    assert!(!flush.holds(&mut config, t_req, flush_inputs(9_990)));
    assert_eq!(flush, EnergyFlush::Undecided);
    let Some(Step::Run(op)) = config.poll_write(t_req + 5) else {
        panic!("the Off goes first")
    };
    assert_eq!(op.key(), RecordKey::User);
    config.done(t_req + 300, op.key(), OpResult::unlatched(true));
    assert!(flush.holds(&mut config, t_req, flush_inputs(9_700)));
    assert_eq!(flush, EnergyFlush::Asked);
    // Too little of the bound left while the others are not clear: skipped.
    let mut config = unit_with_unsaved_energy();
    let mut flush = EnergyFlush::default();
    let late = FlushInputs {
        others_clear: false,
        ..flush_inputs(4_999)
    };
    assert!(!flush.holds(&mut config, t_req, late));
    assert_eq!(flush, EnergyFlush::Skipped);
}

/// `config` spec, "A reached session limit is stored at once": a restart asked right after core 1
/// published the limit as reached waits, though the `config` task has not observed it yet.
#[test]
fn scenario_restart_right_after_the_limit_is_reached() {
    use api::reset::restart_waits_for_user_write as waits;
    use evse_core::charger::{LimitValue, SessionLimit, SessionLimitView};
    let limit = |reached| SessionLimit {
        value: LimitValue::DurationS(7_200),
        from: 0,
        reached,
    };
    let view = |reached| SessionLimitView {
        limit: limit(reached),
        used: if reached { 7_200 } else { 7_199 },
    };
    let mut config = ConfigManager::load(&[], [1, 2, 3]);
    // Before the image mark the limit is not written at all (design D6).
    config.image_confirmed();
    let normal = config.boot_settings();
    config.observe_user(0, &normal, Some(limit(false)), false);
    store_due(&mut config, 0);
    assert!(!waits(
        &mut config,
        Some((&normal, Some(view(false)), false)),
        100
    ));
    assert!(
        waits(&mut config, Some((&normal, Some(view(true)), false)), 120),
        "the last check sees it"
    );
    let Some(Step::Run(op)) = config.poll_write(121) else {
        panic!("a reached limit is due at once")
    };
    assert!(
        waits(&mut config, Some((&normal, Some(view(true)), false)), 130),
        "store in flight"
    );
    config.done(140, op.key(), OpResult::unlatched(true));
    assert!(!waits(
        &mut config,
        Some((&normal, Some(view(true)), false)),
        150
    ));
}

// ---- the sessions that wait, before a restart (m4-session-history D4) ----

/// A session of 1 kWh that closed at 100 s: neither the meter nor the session is stored.
fn unit_with_a_closed_session() -> ConfigManager {
    use evse_core::charger::EnergyCounters;
    let mut config = unit_with_unsaved_energy();
    config.restore_history(config::HistoryStorage::Usable, []);
    let mut counters = EnergyCounters {
        energy_nj: 10_000_000_000_000,
        charge_ms: 10,
        presence: Some(true),
        settled: true,
        reading_at_ms: Some(11),
        ..EnergyCounters::default()
    };
    let _ = config.observe_energy(11, 11, &counters, None);
    counters.energy_nj += 3_600_000_000_000_000;
    counters.presence = Some(false);
    counters.reading_at_ms = Some(100_010);
    let _ = config.observe_energy(100_010, 100_010, &counters, None);
    assert_eq!(config.history().len(), 1);
    config
}

/// The restart asked at `T_REQ_MS`, checked every 10 ms by a loop like the one of `restart.rs`, and
/// the `config` task: the store of the meter takes `meter_ms`, the other operations `op_ms`.
struct LastWrites {
    config: ConfigManager,
    flush: api::reset::EnergyFlush,
    meter_ms: u64,
    op_ms: u64,
    row: config::HistoryResult,
    /// An Off commanded this long after the first `off_during` starts.
    off_after_ms: Option<u64>,
    off_during: &'static str,
    /// The first write of the Off is refused.
    off_refused: bool,
    /// A settings store is in flight for this long after the request.
    busy_ms: u64,
}

/// 10 s after the session closed.
const T_REQ_MS: u64 = 110_010;

impl LastWrites {
    fn new(meter_ms: u64, op_ms: u64) -> Self {
        LastWrites {
            config: unit_with_a_closed_session(),
            flush: Default::default(),
            meter_ms,
            op_ms,
            row: config::HistoryResult::Done,
            off_after_ms: None,
            off_during: "row",
            off_refused: false,
            busy_ms: 0,
        }
    }

    /// The starts of the operations, after the request, and the time of the reset.
    fn run(&mut self) -> (Vec<(u64, &'static str)>, u64) {
        let mut started = Vec::new();
        let mut in_flight: Option<(u64, Step)> = None;
        let mut off_at_ms = u64::MAX;
        for waited_ms in (0..=api::reset::RESTART_WAIT_MS).step_by(10) {
            let now = T_REQ_MS + waited_ms;
            if let Some((_, step)) = in_flight.take_if(|(end, _)| *end <= now) {
                match step {
                    Step::Run(op) => {
                        let refused =
                            op.key() == RecordKey::User && std::mem::take(&mut self.off_refused);
                        self.config
                            .done(now, op.key(), OpResult::unlatched(!refused));
                    }
                    Step::History(_) => self.config.done_history(now, self.row),
                    Step::Certificate(op) => panic!("no certificate here: {op:?}"),
                    Step::Report(_) => {}
                }
            }
            if now >= off_at_ms {
                let off = UserSettings {
                    mode: Mode::Off,
                    ..self.config.boot_settings()
                };
                self.config.observe_user(now, &off, None, false);
                off_at_ms = u64::MAX;
            }
            // The restart's check, then the turn of the `config` task that it wakes.
            let user_write = self.config.user_write_pending();
            let busy = waited_ms < self.busy_ms;
            let inputs = api::reset::FlushInputs {
                others_clear: in_flight.is_none() && !busy,
                ..flush_inputs(api::reset::RESTART_WAIT_MS - waited_ms)
            };
            let flush = self.flush.holds(&mut self.config, T_REQ_MS, inputs);
            let rows =
                self.flush
                    .history_holds(&mut self.config, T_REQ_MS, now, inputs.remaining_ms);
            if !(user_write || flush || rows || busy || in_flight.is_some()) {
                return (started, waited_ms);
            }
            if busy {
                continue;
            }
            if let Some(step) = self.config.poll_write(now) {
                let name = match &step {
                    Step::Run(op) if op.key() == RecordKey::Energy => "meter",
                    Step::Run(op) if op.key() == RecordKey::User => "user",
                    Step::History(_) => "row",
                    other => panic!("not expected here: {other:?}"),
                };
                if name == self.off_during {
                    if let Some(after_ms) = self.off_after_ms.take() {
                        off_at_ms = now + after_ms;
                    }
                }
                started.push((waited_ms, name));
                let took_ms = if name == "meter" {
                    self.meter_ms
                } else {
                    self.op_ms
                };
                in_flight = Some((now + took_ms, step));
            }
        }
        (started, api::reset::RESTART_WAIT_MS)
    }
}

/// The meter goes first, then the session, one flash call at a time.
#[test]
fn scenario_restart_asked_after_an_unplug() {
    let mut unit = LastWrites::new(50, 50);
    assert_eq!(unit.run(), (vec![(0, "meter"), (50, "row")], 100));
    assert!(!unit.config.energy_save_pending());

    // The sector is erased first: the row needs a second permission.
    let mut unit = LastWrites::new(50, 50);
    unit.row = config::HistoryResult::RowLeft;
    let (started, waited_ms) = unit.run();
    assert_eq!(started[..3], [(0, "meter"), (50, "row"), (100, "row")]);
    let last = started.last().unwrap();
    assert_eq!(*last, (5_000, "row"), "a call that never writes the row");
    assert_eq!(waited_ms, 5_050);
}

#[test]
fn a_session_that_cannot_be_stored_does_not_hold_the_restart() {
    let mut unit = LastWrites::new(50, 50);
    unit.row = config::HistoryResult::Failed;
    assert_eq!(unit.run(), (vec![(0, "meter"), (50, "row")], 100));
}

/// The flush takes 5000 ms, or a little more: 5000 ms are left, or less.
#[test]
fn scenario_restart_with_little_time_left() {
    let mut unit = LastWrites::new(5_000, 600);
    assert_eq!(unit.run(), (vec![(0, "meter"), (5_000, "row")], 5_600));
    let mut unit = LastWrites::new(5_010, 600);
    assert_eq!(unit.run(), (vec![(0, "meter")], 5_010));
}

/// The last row starts with 5000 ms left; with an Off behind it, both slow, the Off is just in time.
#[test]
fn scenario_off_during_the_last_write_before_a_restart() {
    for off_after_ms in [10, 1_250, 2_500] {
        let mut unit = LastWrites::new(5_000, 2_500);
        unit.off_after_ms = Some(off_after_ms);
        let started = vec![(0, "meter"), (5_000, "row"), (7_500, "user")];
        assert_eq!(unit.run(), (started, 10_000), "{off_after_ms}");
        assert!(!unit.config.user_write_pending());
    }
}

/// `m4-restart-waits` D2: the slowest meter store measured (3300 ms), asked at the last moment, an
/// Off commanded at its end and the first write of that Off refused: the Off is still stored.
#[test]
fn an_off_behind_a_slow_meter_store_is_stored_before_the_restart() {
    let mut unit = LastWrites::new(3_300, 250);
    unit.busy_ms = 5_000;
    unit.off_during = "meter";
    unit.off_after_ms = Some(3_290);
    unit.off_refused = true;
    let started = vec![(5_000, "meter"), (8_300, "user"), (9_550, "user")];
    assert_eq!(unit.run(), (started, 9_800));
    assert!(!unit.config.user_write_pending());
}

/// `scenario_restart_with_little_time_left`, to the millisecond, and a permission used too late.
#[test]
fn the_permission_of_a_restart_ends_5_s_before_its_limit() {
    use api::reset::EnergyFlush;
    let due = || {
        let mut config = unit_with_a_closed_session();
        let op = energy_store_starts(&mut config, 400_000);
        config.done(400_000, op.key(), OpResult::unlatched(true));
        config
    };
    let now = 400_010;
    for (remaining_ms, start_ms, allowed) in [
        (4_999, now, false),
        (5_000, now, true),
        (5_000, now + 1, false),
        (10_000, now + 5_000, true),
        (10_000, now + 5_001, false),
    ] {
        let mut config = due();
        let holds = EnergyFlush::Skipped.history_holds(&mut config, now, now, remaining_ms);
        assert_eq!(holds, remaining_ms >= 5_000);
        let step = config.poll_write(start_ms);
        assert_eq!(step.is_some(), allowed, "{remaining_ms} {start_ms}");
        if !allowed {
            assert!(config.next_deadline_ms().is_none_or(|t| t > start_ms));
        }
    }
    // Not before the flush is decided, nor while it is waited for.
    let mut config = due();
    assert!(!EnergyFlush::Undecided.history_holds(&mut config, now, now, 10_000));
    assert!(config.poll_write(now).is_none());
}

/// `config` spec: a history that cannot be erased does not let a restart cut the reset.
#[test]
fn scenario_history_that_cannot_be_erased() {
    use api::reset::{restart_waits_for_reset, EnergyFlush};
    let mut config = unit_with_a_closed_session();
    config.factory_reset(T_REQ_MS);
    let mut now = T_REQ_MS;
    while !config.reset_complete() {
        let stalled = config.warnings().reset_stalled;
        assert!(restart_waits_for_reset(Latch::Erasing, false, stalled));
        // The gate of the restart is for rows only.
        let mut flush = EnergyFlush::Skipped;
        assert!(!flush.holds(&mut config, T_REQ_MS, flush_inputs(0)));
        assert!(!flush.history_holds(&mut config, T_REQ_MS, now, 0));
        while let Some(step) = config.poll_write(now) {
            match step {
                Step::Run(op) => {
                    config.done(now, op.key(), OpResult::unlatched(true));
                }
                Step::History(_) => config.done_history(now, config::HistoryResult::Failed),
                Step::Certificate(op) => panic!("no certificate here: {op:?}"),
                Step::Report(_) => {}
            }
        }
        now += 100;
        assert!(now < T_REQ_MS + 10_000, "the reset goes on");
    }
}

// ---- the settings that wait for their delay, before a restart (m4-restart-saves-settings) ----

use api::reset::RestartKind;
use evse_core::charger::{LimitValue, SessionLimit, SessionLimitView};

/// The flash of a unit: the records written, the latest one last.
type Flash = Vec<(RecordKey, Vec<u8>)>;

fn boot(flash: &Flash) -> ConfigManager {
    let stored: Vec<_> = flash.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    ConfigManager::load(&stored, [1, 2, 3])
}

/// The state of the charger that the configuration observes.
struct Live {
    settings: UserSettings,
    limit: Option<SessionLimit>,
}

type Change = fn(&mut ConfigManager, &mut Live, u64);

/// A unit at 14 A, everything stored, takes `change` at 100 s and has a restart asked 12 s later.
/// The checks are those of `restart.rs`.
struct RestartAfter {
    kind: RestartKind,
    change: Change,
    /// Other changes, this long after `change`.
    then: Vec<(u64, Change)>,
    /// 1 kWh is counted with `change`.
    energy: bool,
    read_only: bool,
    /// How long the store of this rank after the request takes, and whether it succeeds.
    store: fn(usize) -> (u64, bool),
}

struct Restarted {
    next: ConfigManager,
    waited_ms: u64,
    /// The stores started after the request, and when.
    stores: Vec<(u64, RecordKey)>,
}

const CHANGE_MS: u64 = 100_000;
const ASKED_MS: u64 = CHANGE_MS + 12_000;

impl RestartAfter {
    fn new(kind: RestartKind, change: Change) -> Self {
        RestartAfter {
            kind,
            change,
            then: Vec::new(),
            energy: false,
            read_only: false,
            store: |_| (250, true),
        }
    }

    fn run(self) -> Restarted {
        use api::reset::{
            restart_allows_user_write, restart_waits_for_user_write, EnergyFlush, FlushInputs,
            SettleCheck, SettleWait,
        };
        use evse_core::charger::EnergyCounters;

        let installer = Record::Installer(validate_installer(32_000, 1).expect("valid"));
        let bytes = encode(&installer).expect("encodes").to_vec();
        let mut flash: Flash = vec![(RecordKey::Installer, bytes)];
        let mut config = boot(&flash);
        config.image_confirmed();
        let mut live = Live {
            settings: UserSettings {
                mode: Mode::Normal,
                permanent_ma: 14_000,
                ..config.boot_settings()
            },
            limit: None,
        };
        let mut in_flight: Option<(u64, bool, RecordKey, Vec<u8>)> = None;
        let mut stores = Vec::new();
        let mut wait = SettleWait::new(self.kind, ASKED_MS);
        let mut check_at_ms = ASKED_MS;
        let mut flush = EnergyFlush::default();
        for now in (0..).step_by(10) {
            if let Some((_, ok, key, bytes)) = in_flight.take_if(|(end, ..)| *end <= now) {
                config.done(now, key, OpResult::unlatched(ok));
                if ok {
                    flash.push((key, bytes));
                }
            }
            if now == CHANGE_MS {
                assert_eq!(boot(&flash).boot_settings().permanent_ma, 14_000);
                (self.change)(&mut config, &mut live, now);
                if self.energy {
                    let counters = EnergyCounters {
                        energy_nj: 3_600_000_000_000_000,
                        charge_ms: 10,
                        ..EnergyCounters::default()
                    };
                    let _ = config.observe_energy(now, now, &counters, None);
                }
            }
            for (at, then) in &self.then {
                if CHANGE_MS + at == now {
                    then(&mut config, &mut live, now);
                }
            }
            config.observe_user(now, &live.settings, live.limit, false);
            if now == check_at_ms {
                let remaining_ms = wait.remaining_ms(now);
                let check = wait.check(now, false, || {
                    let store = in_flight.is_some();
                    restart_allows_user_write(&mut config, now, remaining_ms, !self.read_only);
                    let limit = live.limit.map(|limit| SessionLimitView { limit, used: 0 });
                    let latest = Some((&live.settings, limit, false));
                    let user_write = restart_waits_for_user_write(&mut config, latest, now);
                    let inputs = FlushInputs {
                        remaining_ms,
                        read_only: self.read_only,
                        others_clear: !store,
                    };
                    let energy = flush.holds(&mut config, ASKED_MS, inputs);
                    !(store || user_write || energy)
                });
                match check {
                    SettleCheck::CheckAgainIn(ms) => check_at_ms += ms,
                    SettleCheck::Settled | SettleCheck::GaveUp => {
                        return Restarted {
                            next: boot(&flash),
                            waited_ms: now - ASKED_MS,
                            stores,
                        }
                    }
                }
            }
            if in_flight.is_none() {
                if let Some(Step::Run(config::Op::Write { key, bytes })) = config.poll_write(now) {
                    let (ms, ok) = if now < ASKED_MS {
                        (250, true)
                    } else {
                        (self.store)(stores.len())
                    };
                    in_flight = Some((now + ms, ok, key, bytes.to_vec()));
                    if now >= ASKED_MS {
                        stores.push((now - ASKED_MS, key));
                    }
                }
            }
            // The `config` task sleeps until this deadline: one in the past would never let it.
            if in_flight.is_none() {
                assert!(config.next_deadline_ms().is_none_or(|t| t > now), "{now}");
            }
        }
        unreachable!("the wait ends")
    }
}

/// `Unattended`: also the one of an update that has switched.
const KINDS: [RestartKind; 2] = [RestartKind::Requested, RestartKind::Unattended];

fn set_16_a(_: &mut ConfigManager, live: &mut Live, _: u64) {
    live.settings.permanent_ma = 16_000;
}

fn set_off(_: &mut ConfigManager, live: &mut Live, _: u64) {
    live.settings.mode = Mode::Off;
}

/// Test charger, 2026-12-29: 16 A set 12 s before a restart came back as 14 A.
#[test]
fn scenario_restart_right_after_a_new_current_limit() {
    for kind in KINDS {
        let after = RestartAfter::new(kind, set_16_a).run();
        assert_eq!(after.next.boot_settings().permanent_ma, 16_000, "{kind:?}");
        assert_eq!(after.stores, [(0, RecordKey::User)]);
        assert_eq!(
            after.waited_ms,
            250u64.next_multiple_of(kind.check_every_ms())
        );
    }
}

/// The higher current must not come back.
#[test]
fn scenario_update_right_after_a_lower_limit() {
    for kind in KINDS {
        let after = RestartAfter::new(kind, |_, live, _| live.settings.permanent_ma = 8_000).run();
        assert_eq!(after.next.boot_settings().permanent_ma, 8_000, "{kind:?}");
    }
}

#[test]
fn scenario_restart_right_after_a_new_schedule() {
    use evse_core::schedule::Schedule;
    for kind in KINDS {
        let change: Change = |config, _, now| {
            let new = Schedule {
                goal_wh: Some(5_000),
                ..Schedule::default()
            };
            config.set_schedule(now, &new).expect("valid");
        };
        let after = RestartAfter::new(kind, change).run();
        assert_eq!(after.next.schedule().goal_wh, Some(5_000), "{kind:?}");
    }
}

#[test]
fn scenario_restart_right_after_a_new_session_limit() {
    const LIMIT: SessionLimit = SessionLimit {
        value: LimitValue::EnergyWh(10_000),
        from: 0,
        reached: false,
    };
    for kind in KINDS {
        let after = RestartAfter::new(kind, |_, live, _| live.limit = Some(LIMIT)).run();
        assert_eq!(after.next.boot_session_limit(), Some(LIMIT), "{kind:?}");
    }
}

/// Normal is written 4 s before the request, then Off; Normal again waits for its rate limit.
#[test]
fn scenario_restart_right_after_a_mode_held_by_its_rate_limit() {
    let set_normal: Change = |_, live, _| live.settings.mode = Mode::Normal;
    for kind in KINDS {
        let mut after = RestartAfter::new(kind, set_off);
        after.then = vec![(8_000, set_normal), (9_000, set_off), (10_000, set_normal)];
        let after = after.run();
        assert_eq!(after.next.boot_settings().mode, Mode::Normal, "{kind:?}");
        assert_eq!(after.stores, [(0, RecordKey::User)], "not stored before");
    }
}

/// The meter is saved before a restart, also when a setting still waited for its delay.
#[test]
fn scenario_restart_with_an_unsaved_limit_and_energy_to_save() {
    let same: Change = |_, _, _| {};
    for kind in KINDS {
        for (change, first) in [(same, None), (set_16_a as Change, Some(RecordKey::User))] {
            let mut after = RestartAfter::new(kind, change);
            after.energy = true;
            let after = after.run();
            assert_eq!(after.next.boot_session().total_mwh, 1_000_000, "{kind:?}");
            let keys: Vec<_> = after.stores.iter().map(|(_, key)| *key).collect();
            let expected: Vec<_> = first.into_iter().chain([RecordKey::Energy]).collect();
            assert_eq!(keys, expected, "{kind:?}");
        }
    }
}

/// A setting changed between two checks 1 s apart, by the unattended restart that waits for a store.
#[test]
fn a_setting_changed_while_the_restart_waits_is_stored() {
    for kind in KINDS {
        let mut after = RestartAfter::new(kind, set_16_a);
        after.store = |_| (3_300, true);
        after.then = vec![(13_500, |_, live, _| live.settings.permanent_ma = 8_000)];
        let after = after.run();
        assert_eq!(after.next.boot_settings().permanent_ma, 8_000, "{kind:?}");
        assert_eq!(after.stores.len(), 2);
    }
}

/// D2: a settings write that starts with 5000 ms left (the first four are refused) and takes 3300 ms,
/// an Off commanded at its end, itself refused once.
#[test]
fn scenario_off_during_the_write_of_a_setting() {
    let mut after = RestartAfter::new(RestartKind::Requested, set_16_a);
    after.store = |rank| match rank {
        4 => (3_300, true),
        _ => (250, rank > 5),
    };
    after.then = vec![(12_000 + 8_290, set_off)];
    let after = after.run();
    assert_eq!(after.next.boot_settings().mode, Mode::Off);
    let starts: Vec<_> = after.stores.iter().map(|(at, _)| *at).collect();
    assert_eq!(starts, [0, 1_250, 2_500, 3_750, 5_000, 8_300, 9_550]);
    assert_eq!(after.waited_ms, 9_800);
}

#[test]
fn a_user_write_starts_before_a_restart_with_5_s_left_at_least() {
    use api::reset::{restart_allows_user_write, restart_waits_for_user_write as waits};
    let now = 100;
    for (remaining_ms, ready, start_ms, allowed) in [
        (5_000, true, now, true),
        (4_999, true, now, false),
        (5_000, true, now + 1, false),
        (6_000, true, now + 1_000, true),
        (6_000, true, now + 1_001, false),
        (10_000, false, now, false),
    ] {
        let mut config = ConfigManager::load(&[], [1, 2, 3]);
        let mut settings = config.boot_settings();
        config.observe_user(0, &settings, None, false);
        store_due(&mut config, 0);
        settings.mode = Mode::Solar;
        config.observe_user(0, &settings, None, false);
        store_due(&mut config, 0);
        settings.mode = Mode::Normal;
        config.observe_user(now, &settings, None, false);
        restart_allows_user_write(&mut config, now, remaining_ms, ready);
        let case = format!("{remaining_ms} {ready} {start_ms}");
        // The check that gives the permission; the write may start later.
        let holds = waits(&mut config, Some((&settings, None, false)), now);
        assert_eq!(holds, ready && remaining_ms >= 5_000, "{case}");
        assert_eq!(config.poll_write(start_ms).is_some(), allowed, "{case}");
        if !allowed {
            // Not in the past: the `config` task would never sleep.
            assert!(
                config.next_deadline_ms().is_none_or(|t| t > start_ms),
                "{case}"
            );
        }
    }
}

/// Every write fails: tried while 5 s are left, then the unit restarts with what is stored.
#[test]
fn scenario_unsaved_limit_with_storage_that_fails() {
    for kind in KINDS {
        let mut after = RestartAfter::new(kind, set_16_a);
        after.store = |_| (250, false);
        let after = after.run();
        assert_eq!(after.next.boot_settings().permanent_ma, 14_000);
        let last_start = kind.wait_ms() - 5_000;
        assert!(after.stores.len() > 3, "tried again");
        assert!(after.stores.iter().all(|(at, _)| *at <= last_start + 1_000));
        assert!(
            (last_start..=last_start + 2_000).contains(&after.waited_ms),
            "{kind:?}: {}",
            after.waited_ms
        );
        // Read-only: nothing to wait for.
        let mut after = RestartAfter::new(kind, set_16_a);
        after.read_only = true;
        assert_eq!(after.run().waited_ms, 0);
    }
    // One failure only.
    let mut after = RestartAfter::new(RestartKind::Requested, set_16_a);
    after.store = |rank| (250, rank > 0);
    let after = after.run();
    assert_eq!(after.next.boot_settings().permanent_ma, 16_000);
    assert_eq!(after.waited_ms, 1_500);
}
