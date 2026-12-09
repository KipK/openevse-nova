//! Task 4.6: factory reset and restart, L1. The real `Charger` behind the harness, the real
//! `InstallerAuth` and `ConfigManager`; the glue (channel, clock, flash writer) is played by the
//! test. Every response goes through `assert_declared`.
use api::auth::Authorized;
use api::error::ApiError;
use api::installer_auth::{InstallerAuth, LoginStep};
use api::pin::STEP_ITERATIONS;
use api::queue::Slots;
use api::reset::{self, Progress, ResetFlow, ResetLatch, PAUSE_WAIT_MS};
use api::route::{dispatch, Call, Gated};
use api::state::Snapshot;
use config::{ConfigManager, Step};
use evse_core::charger::{Accepted, ChargeStatus, Command, LinkStatus, Mode, PauseCause, PausedBy};

use crate::charger_support::ChargerHarness;
use crate::commands::charging;
use crate::contract::assert_declared;
use crate::samples::{error_exchange, exchange, request, sample, Exchange, POLICY};

const PIN: &str = "482916";
const RESET: &str = "/api/v1/installer/factory-reset";
const CONFIRMED: &str = r#"{"confirm":"factory-reset","current_pin":"482916"}"#;

struct Rig {
    auth: InstallerAuth,
    config: ConfigManager,
    header: Vec<u8>,
    slots: Slots,
    latch: ResetLatch,
}

impl Rig {
    /// A claimed unit with one installer session.
    fn new() -> Self {
        let config = ConfigManager::load(&[], [1, 2, 3]);
        let mut rig = Rig {
            header: Vec::new(),
            slots: Slots::new(),
            latch: ResetLatch::new(),
            auth: InstallerAuth::from_config(&config),
            config,
        };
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

    fn finish_pin_write(&mut self) {
        use api::installer_auth::PinPoll;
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
                Some(Step::Run(op)) => {
                    if let Some(c) = self.config.done(0, op.key(), true) {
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

    /// POST to the reset route: the gated call, or the rendered refusal of the router.
    fn reset_call<'a>(
        body: &'a str,
        header: Option<&'a [u8]>,
    ) -> Result<Gated<'a, api::route::FactoryReset, Authorized>, Exchange> {
        let mut req = request("POST", RESET, body);
        req.authorization = header;
        match dispatch(&POLICY, &req) {
            Ok(Call::FactoryReset(g)) => Ok(g),
            Ok(_) => panic!("not the reset route"),
            Err(e) => Err(error_exchange(e)),
        }
    }

    fn begin(&mut self, body: &str, now_ms: u64) -> Result<ResetFlow<'_>, ApiError> {
        let header = self.header.clone();
        let gated = Self::reset_call(body, Some(&header)).expect("routed");
        ResetFlow::begin(
            &mut self.auth,
            gated,
            Some(&header),
            now_ms,
            &self.slots,
            &self.latch,
        )
    }
}

fn declared(e: ApiError) -> Exchange {
    let ex = error_exchange(e);
    assert_declared("POST", RESET, &ex);
    sample("Empty", &format!("reset_{}", ex.status), &ex);
    ex
}

fn snapshot(h: &ChargerHarness) -> Snapshot {
    Snapshot::read(&h.ch, h.now)
}

#[test]
fn scenario_unconfirmed_factory_reset() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let from = h.sent.len();
    let err = rig
        .begin(r#"{"current_pin":"482916"}"#, h.now)
        .expect_err("no confirmation");
    assert_eq!(err, ApiError::InvalidBody);
    let ex = declared(err);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (400, r#"{"error":{"code":"invalid_body"}}"#)
    );
    h.advance(5000);
    assert!(!rig.latch.is_active());
    assert!(!rig.config.is_resetting(), "nothing erased");
    assert!(h.control_frames_from(from).is_empty(), "no `$FS`");
    assert_eq!(h.ch.state(h.now).settings.mode, Mode::Normal);
    // The refused body counted nothing: the same session can still reset.
    assert!(rig.begin(CONFIRMED, h.now).is_ok());
}

/// Drives a flow to its end the way the glue does. `charger` runs queued commands on the real
/// charger; the snapshot is read from it at each poll.
fn drive(
    rig: &mut Rig,
    flow_body: &str,
    h: &mut ChargerHarness,
    tick_ms: u64,
    max_polls: u32,
) -> Result<(), ApiError> {
    let header = rig.header.clone();
    let gated = Rig::reset_call(flow_body, Some(&header)).expect("routed");
    let mut flow = ResetFlow::begin(
        &mut rig.auth,
        gated,
        Some(&header),
        h.now,
        &rig.slots,
        &rig.latch,
    )?;
    for _ in 0..max_polls {
        let snap = snapshot(h);
        match flow.step(&mut rig.auth, &snap, h.now, STEP_ITERATIONS)? {
            Progress::Send(queued) => {
                assert_eq!(queued.command, Command::SetMode(Mode::Off));
                assert!(rig.slots.run(&queued, h.now, |cmd| {
                    h.command(cmd).map(|settings_rev| Accepted { settings_rev })
                }));
            }
            Progress::Yield => h.advance(tick_ms),
            Progress::Accepted => return Ok(()),
        }
    }
    panic!("the reset neither accepted nor failed");
}

#[test]
fn scenario_factory_reset_during_a_charge() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    assert_eq!(h.ch.state(h.now).status, ChargeStatus::Charging);
    let from = h.sent.len();
    drive(&mut rig, CONFIRMED, &mut h, 250, 100).expect("accepted");
    // `$FS` was sent, and the controller really stopped before the erase was allowed.
    assert!(h.index_of(from, "FS").is_some(), "`$FS` sent");
    let s = h.ch.state(h.now);
    assert_eq!(s.settings.mode, Mode::Off);
    assert!(
        matches!(s.status, ChargeStatus::Paused { .. }),
        "stopped: {:?}",
        s.status
    );
    assert!(!rig.config.is_resetting(), "the erase has not started yet");
    // The glue answers 202, then erases.
    let ex = exchange(reset::render_accepted);
    assert_declared("POST", RESET, &ex);
    sample("Empty", "reset_accepted", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (202, "{}"));
    rig.config.factory_reset(h.now);
    assert!(rig.config.is_resetting());

    // A user resume during the erases is refused with 503 busy and never reaches the charger.
    assert!(rig.latch.is_active());
    let busy = error_exchange(rig.latch.admit_user_command().unwrap_err());
    assert_declared("POST", "/api/v1/commands/resume", &busy);
    sample("Empty", "resume_during_reset", &busy);
    assert_eq!(
        (busy.status, busy.body.as_str()),
        (503, r#"{"error":{"code":"busy"}}"#)
    );
    // The erases run to the end; nothing resumes the charge, then or later.
    for _ in 0..50 {
        match rig.config.poll_write(h.now) {
            Some(Step::Run(op)) => {
                let _ = rig.config.done(h.now, op.key(), true);
            }
            Some(Step::Report(_)) | None => {}
        }
        h.advance(500);
    }
    assert!(rig.config.reset_complete());
    assert_eq!(h.count(from, "FE"), 0, "no resume frame");
    assert!(matches!(
        h.ch.state(h.now).status,
        ChargeStatus::Paused { .. }
    ));
}

/// The state document of the stuck controller: still charging, Off already applied.
fn still_charging(mut s: Snapshot) -> Snapshot {
    s.state.status = ChargeStatus::Charging;
    s
}

#[test]
fn scenario_pause_not_confirmed() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let header = rig.header.clone();
    let gated = Rig::reset_call(CONFIRMED, Some(&header)).unwrap();
    let mut flow = ResetFlow::begin(
        &mut rig.auth,
        gated,
        Some(&header),
        h.now,
        &rig.slots,
        &rig.latch,
    )
    .unwrap();
    let queued = loop {
        match flow
            .step(&mut rig.auth, &snapshot(&h), h.now, STEP_ITERATIONS)
            .unwrap()
        {
            Progress::Send(q) => break q,
            Progress::Yield => {}
            Progress::Accepted => panic!("accepted before Off"),
        }
    };
    assert!(rig.slots.run(&queued, h.now, |cmd| {
        h.command(cmd).map(|settings_rev| Accepted { settings_rev })
    }));
    // Collects the reply: the wait starts here.
    let t0 = h.now;
    assert!(matches!(
        flow.step(&mut rig.auth, &snapshot(&h), t0, 1).unwrap(),
        Progress::Yield
    ));
    // 1 ms before the end: still waiting.
    let late = still_charging(snapshot(&h));
    let mut at = |now: u64| {
        let mut s = late;
        s.read_at_ms = now;
        flow.step(&mut rig.auth, &s, now, 1)
    };
    assert!(matches!(at(t0 + PAUSE_WAIT_MS - 1), Ok(Progress::Yield)));
    let err = at(t0 + PAUSE_WAIT_MS).expect_err("10000 ms, still charging");
    assert_eq!(err, ApiError::PauseNotConfirmed);
    let ex = declared(err);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"pause_not_confirmed"}}"#)
    );
    drop(flow);
    assert!(!rig.config.is_resetting(), "nothing erased");
    assert!(!rig.latch.is_active(), "users can act again");
    assert_eq!(h.ch.state(h.now).settings.mode, Mode::Off, "Off stays");
}

#[test]
fn only_a_fresh_snapshot_after_off_confirms_the_stop() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let header = rig.header.clone();
    let gated = Rig::reset_call(CONFIRMED, Some(&header)).unwrap();
    let mut flow = ResetFlow::begin(
        &mut rig.auth,
        gated,
        Some(&header),
        h.now,
        &rig.slots,
        &rig.latch,
    )
    .unwrap();
    let queued = loop {
        if let Progress::Send(q) = flow
            .step(&mut rig.auth, &snapshot(&h), h.now, STEP_ITERATIONS)
            .unwrap()
        {
            break q;
        }
    };
    assert!(rig.slots.run(&queued, h.now, |cmd| {
        h.command(cmd).map(|settings_rev| Accepted { settings_rev })
    }));
    let t0 = h.now;
    flow.step(&mut rig.auth, &snapshot(&h), t0, 1).unwrap();
    let paused = ChargeStatus::Paused {
        by: PausedBy::Nova(PauseCause::ModeOff),
    };
    let base = snapshot(&h);
    let mut try_with = |edit: &dyn Fn(&mut Snapshot), now: u64| {
        let mut s = base;
        s.read_at_ms = now;
        s.state.status = paused;
        edit(&mut s);
        flow.step(&mut rig.auth, &s, now, 1)
    };
    // Read before Off was applied, mode not Off, too old, resuming, connected, unknown: no.
    for (name, edit) in [
        (
            "read before Off",
            Box::new(|s: &mut Snapshot| s.read_at_ms = t0 - 1) as Box<dyn Fn(&mut Snapshot)>,
        ),
        (
            "mode normal",
            Box::new(|s| s.state.settings.mode = Mode::Normal),
        ),
        (
            "resuming",
            Box::new(|s| {
                s.state.status = ChargeStatus::Paused {
                    by: PausedBy::Nova(PauseCause::Resuming),
                }
            }),
        ),
        (
            "connected",
            Box::new(|s| s.state.status = ChargeStatus::Connected),
        ),
        (
            "unknown",
            Box::new(|s| s.state.status = ChargeStatus::Unknown),
        ),
    ] {
        let r = try_with(&*edit, t0 + 100);
        assert!(matches!(r, Ok(Progress::Yield)), "{name}: {r:?}");
    }
    // A snapshot older than the freshness bound at serve time: no.
    let r = try_with(&|s| s.read_at_ms = t0 + 100, t0 + 100 + 1001);
    assert!(matches!(r, Ok(Progress::Yield)), "stale: {r:?}");
    // The link down counts, whatever the status.
    let r = try_with(
        &|s| {
            s.state.link = LinkStatus::Down;
            s.state.status = ChargeStatus::Unknown;
        },
        t0 + 200,
    );
    assert!(matches!(r, Ok(Progress::Accepted)), "link down: {r:?}");
}

#[test]
fn a_user_command_during_the_reset_is_busy_and_never_resumes() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let from = h.sent.len();
    drive(&mut rig, CONFIRMED, &mut h, 250, 100).expect("accepted");
    // The glue asks the latch before queueing a user command; the route is the real one.
    let req = request("POST", "/api/v1/commands/mode", r#"{"mode":"normal"}"#);
    assert!(matches!(dispatch(&POLICY, &req).unwrap(), Call::SetMode(_)));
    let ex = error_exchange(rig.latch.admit_user_command().unwrap_err());
    assert_declared("POST", "/api/v1/commands/mode", &ex);
    assert_eq!(ex.status, 503);
    h.advance(5000);
    assert_eq!(h.count(from, "FE"), 0);
    assert!(h.resumes.is_empty() || h.resumes.iter().all(|t| *t < h.now));
    assert_eq!(h.ch.state(h.now).settings.mode, Mode::Off);
}

#[test]
fn a_second_reset_while_one_runs_is_busy() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    drive(&mut rig, CONFIRMED, &mut h, 250, 100).expect("accepted");
    let err = drive(&mut rig, CONFIRMED, &mut h, 250, 100).expect_err("busy");
    assert_eq!(err, ApiError::Busy);
    assert!(
        rig.latch.is_active(),
        "the first reset still owns the latch"
    );
}

#[test]
fn a_dropped_reset_releases_the_latch() {
    let h = charging(16_000);
    let mut rig = Rig::new();
    {
        let header = rig.header.clone();
        let gated = Rig::reset_call(CONFIRMED, Some(&header)).unwrap();
        let mut flow = ResetFlow::begin(
            &mut rig.auth,
            gated,
            Some(&header),
            h.now,
            &rig.slots,
            &rig.latch,
        )
        .unwrap();
        loop {
            if let Progress::Send(_) = flow
                .step(&mut rig.auth, &snapshot(&h), h.now, STEP_ITERATIONS)
                .unwrap()
            {
                break;
            }
        }
        assert!(rig.latch.is_active());
    } // the client went away
    assert!(!rig.latch.is_active());
    assert_eq!(rig.slots.free_count(), api::queue::SLOTS);
}

#[test]
fn a_wrong_current_pin_is_401_and_counts_toward_the_lockout() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let wrong = r#"{"confirm":"factory-reset","current_pin":"000000"}"#;
    for _ in 0..5 {
        let err = drive(&mut rig, wrong, &mut h, 250, 100).expect_err("wrong pin");
        assert_eq!(err, ApiError::WrongPin);
        let ex = declared(err);
        assert_eq!(ex.status, 401);
    }
    // The fifth failure locks every PIN check, the right PIN included, with no hash run.
    let err = rig.begin(CONFIRMED, h.now).expect_err("locked");
    assert!(matches!(err, ApiError::LockedOut { .. }), "{err:?}");
    let ex = declared(err);
    assert_eq!(ex.status, 429);
    assert!(ex.retry_after_s.is_some());
    assert!(!rig.latch.is_active());
    assert!(!rig.config.is_resetting());
}

#[test]
fn refusals_follow_the_installer_order() {
    let h = charging(16_000);
    let mut rig = Rig::new();
    // No session: 401, whatever the body.
    let gated = Rig::reset_call("{", None).unwrap();
    let err = ResetFlow::begin(&mut rig.auth, gated, None, h.now, &rig.slots, &rig.latch)
        .expect_err("no token");
    assert_eq!(err, ApiError::Unauthorized);
    // A PIN change in flight: 429 before the body is read (a malformed body is not a 400).
    let header = rig.header.clone();
    let change = format!(r#"{{"new_pin":"135790","current_pin":"{PIN}"}}"#);
    let mut req = request("POST", "/api/v1/auth/pin", &change);
    req.authorization = Some(&header);
    let Call::SetPin(g) = dispatch(&POLICY, &req).unwrap() else {
        panic!()
    };
    rig.auth
        .set_pin(g, Some(&header), h.now, [3; 16], 1000)
        .unwrap();
    let gated = Rig::reset_call("{", Some(&header)).unwrap();
    let err = ResetFlow::begin(
        &mut rig.auth,
        gated,
        Some(&header),
        h.now,
        &rig.slots,
        &rig.latch,
    )
    .expect_err("write pending");
    assert!(
        matches!(err, ApiError::LockedOut { retry_after_s: 1 }),
        "{err:?}"
    );
}

fn restart_call(authorization: Option<&[u8]>) -> Gated<'_, (), Authorized> {
    let mut req = request("POST", "/api/v1/installer/restart", "{}");
    req.authorization = authorization;
    let Call::Restart(g) = dispatch(&POLICY, &req).unwrap() else {
        panic!("not restart")
    };
    g
}

#[test]
fn restart_needs_a_session_and_waits_out_a_reset() {
    let mut h = charging(16_000);
    let mut rig = Rig::new();
    let header = rig.header.clone();
    let err =
        reset::restart(&mut rig.auth, restart_call(None), None, h.now, &rig.latch).unwrap_err();
    assert_eq!(err, ApiError::Unauthorized);
    let ok = reset::restart(
        &mut rig.auth,
        restart_call(Some(&header)),
        Some(&header),
        h.now,
        &rig.latch,
    );
    assert!(ok.is_ok());
    let ex = exchange(reset::render_accepted);
    assert_declared("POST", "/api/v1/installer/restart", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (202, "{}"));
    // While a factory reset owns the charger, a restart would cut the erase short.
    drive(&mut rig, CONFIRMED, &mut h, 250, 100).expect("accepted");
    let err = reset::restart(
        &mut rig.auth,
        restart_call(Some(&header)),
        Some(&header),
        h.now,
        &rig.latch,
    )
    .unwrap_err();
    assert_eq!(err, ApiError::Busy);
}

#[test]
fn a_stalled_charger_loop_aborts_the_reset_without_applying_off_later() {
    let h = charging(16_000);
    let mut rig = Rig::new();
    let header = rig.header.clone();
    let gated = Rig::reset_call(CONFIRMED, Some(&header)).unwrap();
    let mut flow = ResetFlow::begin(
        &mut rig.auth,
        gated,
        Some(&header),
        h.now,
        &rig.slots,
        &rig.latch,
    )
    .unwrap();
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
    drop(flow);
    assert!(!rig.latch.is_active());
    assert!(!rig.config.is_resetting());
    assert!(!rig.slots.run(&queued, late, |_| unreachable!("withdrawn")));
}
