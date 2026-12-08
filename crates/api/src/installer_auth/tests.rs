//! `/auth/pin`, the PIN-state answers and the login admission (task 4.4), L1. The firmware glue
//! is played by [`Rig`]: requests go through the real router, credentials through the real
//! `config` manager and its flash-writer loop.

use std::format;
use std::vec::Vec;

use config::{
    encode, validate_installer_max, ConfigManager, Record, RecordKey, Step as WriterStep,
};
use proptest::prelude::*;

use super::*;
use crate::guard::HostPolicy;
use crate::lockout::LEASE_MS;
use crate::pin::STEP_ITERATIONS;
use crate::route::{dispatch, Call, Request};

const POLICY: HostPolicy = HostPolicy {
    hostname: "nova-a1b2c3",
    ipv4: &[],
    dhcp_domain: None,
    extra_host_names: &[],
};
/// The smallest count the record validator accepts, to keep the proptest fast.
const ITERATIONS: u32 = 1000;

fn request<'a>(path: &'a str, body: &'a str, authorization: Option<&'a [u8]>) -> Request<'a> {
    Request {
        method: b"POST",
        path: path.as_bytes(),
        host: Some(b"nova-a1b2c3.local"),
        origin: None,
        content_type: Some(b"application/json"),
        authorization,
        websocket_upgrade: false,
        body: body.as_bytes(),
    }
}

fn pin_body(new: &str, current: Option<&str>) -> std::string::String {
    match current {
        Some(c) => format!(r#"{{"new_pin":"{new}","current_pin":"{c}"}}"#),
        None => format!(r#"{{"new_pin":"{new}"}}"#),
    }
}

#[allow(clippy::large_enum_variant)] // test-only, short-lived
enum LoginStep {
    Pending(Verification),
    /// The `Authorization` header of the new session.
    Session(Vec<u8>),
    Wrong,
}

/// The firmware around one [`InstallerAuth`]: the router, the RNG, the clock and the config
/// manager's flash-writer loop.
struct Rig {
    auth: InstallerAuth,
    config: ConfigManager,
    now_ms: u64,
    random: u8,
}

impl Rig {
    fn new(config: ConfigManager) -> Self {
        Self {
            auth: InstallerAuth::from_config(&config),
            config,
            now_ms: 0,
            random: 0,
        }
    }

    fn fresh() -> Self {
        Self::new(ConfigManager::load(&[], [1, 2, 3]))
    }

    /// Commissioned (installer record present), credentials record missing.
    fn lost_credentials() -> Self {
        let installer = encode(&Record::Installer(validate_installer_max(32000).unwrap())).unwrap();
        Self::new(ConfigManager::load(
            &[(RecordKey::Installer, &installer)],
            [1, 2, 3],
        ))
    }

    fn claimed(pin: &str) -> Self {
        let mut rig = Self::fresh();
        rig.set_pin(&pin_body(pin, None), None).unwrap();
        assert_eq!(rig.finish(true), Ok(()));
        rig
    }

    fn random(&mut self) -> [u8; 16] {
        self.random = self.random.wrapping_add(1);
        [self.random; 16]
    }

    fn set_pin(&mut self, body: &str, authorization: Option<&[u8]>) -> Result<PinTicket, ApiError> {
        let req = request("/api/v1/auth/pin", body, authorization);
        let Call::SetPin(gated) = dispatch(&POLICY, &req)? else {
            panic!("not the PIN route");
        };
        let salt = self.random();
        self.auth
            .set_pin(gated, req.authorization, self.now_ms, salt, ITERATIONS)
    }

    fn begin_login(&mut self, pin: &str) -> Result<Verification, ApiError> {
        let body = format!(r#"{{"pin":"{pin}"}}"#);
        let req = request("/api/v1/auth/login", &body, None);
        let Call::Login(gated) = dispatch(&POLICY, &req)? else {
            panic!("not the login route");
        };
        self.auth.begin_login(gated, self.now_ms)
    }

    /// One step of a login; a match opens a session and yields its `Authorization` header.
    fn step_login(&mut self, v: Verification, iterations: u32) -> LoginStep {
        match v.step(self.auth.lockout_mut(), iterations, self.now_ms) {
            Step::Pending(v) => LoginStep::Pending(v),
            Step::Matched(m) => {
                let random = self.random();
                let token = self.auth.sessions_mut().login(m, random, self.now_ms);
                LoginStep::Session(format!("Bearer {}", token.as_str()).into_bytes())
            }
            Step::Wrong => LoginStep::Wrong,
        }
    }

    fn login(&mut self, pin: &str) -> Result<Vec<u8>, ApiError> {
        let mut v = self.begin_login(pin)?;
        loop {
            match self.step_login(v, STEP_ITERATIONS) {
                LoginStep::Session(header) => return Ok(header),
                LoginStep::Pending(next) => v = next,
                LoginStep::Wrong => return Err(ApiError::WrongPin),
            }
        }
    }

    /// One poll of the PIN write, staging with the manager as the firmware does.
    fn poll(&mut self, iterations: u32) -> Option<(PinTicket, Result<(), ApiError>)> {
        match self.auth.poll_pin(self.now_ms, iterations) {
            PinPoll::Stage(credentials) => {
                let result = self.config.stage_credentials(credentials);
                self.auth.staged(result);
                None
            }
            PinPoll::Done(ticket, result) => Some((ticket, result)),
            PinPoll::Idle | PinPoll::Yield => None,
        }
    }

    /// One turn of the flash writer: the next operation succeeds or fails on flash.
    fn flash(&mut self, ok: bool) {
        match self.config.poll_write(self.now_ms) {
            Some(WriterStep::Run(op)) => {
                if let Some(c) = self.config.done(self.now_ms, op.key(), ok) {
                    self.auth.completed(c);
                }
            }
            Some(WriterStep::Report(c)) => self.auth.completed(c),
            None => {}
        }
    }

    /// Runs the pending write to its outcome.
    fn finish(&mut self, flash_ok: bool) -> Result<(), ApiError> {
        for _ in 0..100 {
            if let Some((_, result)) = self.poll(STEP_ITERATIONS) {
                return result;
            }
            self.flash(flash_ok);
        }
        panic!("the PIN write never ended");
    }

    fn nothing_staged(&mut self) -> bool {
        matches!(self.auth.poll_pin(self.now_ms, 1), PinPoll::Idle)
            && self.config.poll_write(self.now_ms).is_none()
    }
}

#[test]
fn scenario_claim_a_fresh_unit() {
    let mut rig = Rig::fresh();
    assert_eq!(rig.auth.pin_status(), PinStatus::Unclaimed);
    rig.set_pin(r#"{"new_pin":"482916"}"#, None).unwrap();
    assert_eq!(rig.finish(true), Ok(()));
    assert_eq!(rig.auth.pin_status(), PinStatus::Claimed);
    assert_eq!(rig.config.pin_status(), PinStatus::Claimed);
    let stored = rig.config.credentials().unwrap().installer_pin.clone();
    assert_eq!(stored.iterations, ITERATIONS);
    assert!(rig.login("482916").is_ok());
}

#[test]
fn scenario_concurrent_claims() {
    let mut rig = Rig::fresh();
    rig.set_pin(&pin_body("482916", None), None).unwrap();
    // Accepted, still hashing: the unit already counts as claimed.
    assert_eq!(rig.auth.pin_status(), PinStatus::Claimed);
    let second = rig.set_pin(&pin_body("739105", None), None).unwrap_err();
    assert_eq!((second.status(), second.code()), (409, "pin_already_set"));
    // Hashed and staged, the write in progress: still refused, the body unread.
    assert!(rig.poll(u32::MAX).is_none());
    assert_eq!(rig.set_pin("{", None), Err(ApiError::PinAlreadySet));
    assert_eq!(rig.finish(true), Ok(()));
    assert_eq!(rig.login("739105"), Err(ApiError::WrongPin));
    assert!(rig.login("482916").is_ok());
}

#[test]
fn scenario_claim_attempt_on_a_claimed_unit() {
    let mut rig = Rig::claimed("482916");
    let forged = b"Bearer 0123456789abcdef0123456789abcdef".as_slice();
    for (body, header) in [
        (pin_body("739105", None), None),
        (pin_body("739105", Some("482916")), None),
        (pin_body("739105", Some("482916")), Some(forged)),
        ("not json".into(), None),
    ] {
        let e = rig.set_pin(&body, header).unwrap_err();
        assert_eq!((e.status(), e.code()), (401, "unauthorized"));
    }
    assert!(rig.nothing_staged());
    assert_eq!(rig.auth.lockout_mut().failures(), 0);
    assert!(rig.login("482916").is_ok());
}

#[test]
fn scenario_change_with_a_stolen_token() {
    let mut rig = Rig::claimed("482916");
    let token = rig.login("482916").unwrap();
    rig.set_pin(&pin_body("739105", Some("000000")), Some(&token))
        .unwrap();
    let e = rig.finish(true).unwrap_err();
    assert_eq!((e.status(), e.code()), (401, "wrong_pin"));
    assert_eq!(rig.auth.lockout_mut().failures(), 1);
    assert!(rig.nothing_staged());
    // The PIN is unchanged and the session lives on.
    assert!(rig.auth.authorize(Some(&token), rig.now_ms).is_ok());
    assert!(rig.login("482916").is_ok());
}

#[test]
fn scenario_claim_on_a_unit_with_lost_credentials() {
    let mut rig = Rig::lost_credentials();
    assert_eq!(rig.auth.pin_status(), PinStatus::RecoveryRequired);
    let bogus = b"Bearer 0123456789abcdef0123456789abcdef".as_slice();
    for (body, header) in [
        (pin_body("482916", None), None),
        (pin_body("482916", Some("000000")), Some(bogus)),
        ("not json".into(), None),
    ] {
        let e = rig.set_pin(&body, header).unwrap_err();
        assert_eq!((e.status(), e.code()), (409, "recovery_required"));
    }
    assert!(rig.nothing_staged());
    assert_eq!(rig.config.pin_status(), PinStatus::RecoveryRequired);
    // Login and installer routes answer the same, and no lockout slot was taken.
    assert_eq!(
        rig.begin_login("482916").unwrap_err(),
        ApiError::RecoveryRequired
    );
    assert_eq!(
        rig.auth.authorize(None, 0).unwrap_err(),
        ApiError::RecoveryRequired
    );
    assert!(rig.auth.lockout_mut().begin(0).is_ok());
}

#[test]
fn a_change_revokes_every_session_and_replaces_the_pin() {
    let mut rig = Rig::claimed("482916");
    let a = rig.login("482916").unwrap();
    let b = rig.login("482916").unwrap();
    rig.set_pin(&pin_body("739105", Some("482916")), Some(&a))
        .unwrap();
    assert_eq!(rig.finish(true), Ok(()));
    for t in [&a, &b] {
        assert_eq!(
            rig.auth.authorize(Some(t), 1).unwrap_err(),
            ApiError::Unauthorized
        );
    }
    assert_eq!(rig.login("482916"), Err(ApiError::WrongPin));
    assert!(rig.login("739105").is_ok());
}

#[test]
fn a_failed_change_write_keeps_the_pin_and_the_sessions() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    rig.set_pin(&pin_body("739105", Some("482916")), Some(&t))
        .unwrap();
    let e = rig.finish(false).unwrap_err();
    assert_eq!((e.status(), e.code()), (503, "storage_error"));
    assert!(rig.auth.authorize(Some(&t), 1).is_ok());
    assert!(rig.login("482916").is_ok());
}

#[test]
fn a_failed_claim_write_releases_the_claim() {
    let mut rig = Rig::fresh();
    rig.set_pin(&pin_body("482916", None), None).unwrap();
    assert_eq!(rig.finish(false), Err(ApiError::StorageError));
    assert_eq!(rig.auth.pin_status(), PinStatus::Unclaimed);
    assert_eq!(rig.config.pin_status(), PinStatus::Unclaimed);
    rig.set_pin(&pin_body("739105", None), None).unwrap();
    assert_eq!(rig.finish(true), Ok(()));
    assert!(rig.login("739105").is_ok());
}

#[test]
fn a_claim_runs_to_its_end_without_its_client() {
    let mut rig = Rig::fresh();
    // The handler keeps only the ticket; forgetting it changes nothing.
    let _ = rig.set_pin(&pin_body("482916", None), None).unwrap();
    assert_eq!(rig.finish(true), Ok(()));
    assert_eq!(rig.config.pin_status(), PinStatus::Claimed);
}

#[test]
fn a_change_without_current_pin_is_400_and_does_not_count() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    for body in [
        pin_body("739105", None),
        pin_body("739105", Some(&"1".repeat(33))),
    ] {
        assert_eq!(rig.set_pin(&body, Some(&t)), Err(ApiError::InvalidBody));
    }
    assert_eq!(
        rig.set_pin(&pin_body("4829", Some("482916")), Some(&t)),
        Err(ApiError::InvalidField {
            field: "new_pin",
            min: Some(6),
            max: Some(32)
        })
    );
    assert_eq!(rig.auth.lockout_mut().failures(), 0);
    // The slot is free at once, not after the lease.
    assert!(rig.login("482916").is_ok());
}

#[test]
fn an_over_long_login_pin_is_400_and_does_not_count() {
    let mut rig = Rig::claimed("482916");
    let long = "1".repeat(33);
    assert_eq!(rig.begin_login(&long).unwrap_err(), ApiError::InvalidBody);
    assert_eq!(rig.auth.lockout_mut().failures(), 0);
    assert!(rig.login("482916").is_ok());
}

#[test]
fn installer_routes_answer_pin_not_set_until_claimed() {
    let mut rig = Rig::fresh();
    let e = rig.auth.authorize(None, 0).unwrap_err();
    assert_eq!((e.status(), e.code()), (409, "pin_not_set"));
    assert_eq!(rig.begin_login("482916").unwrap_err(), ApiError::PinNotSet);
    rig.set_pin(&pin_body("482916", None), None).unwrap();
    // A pending claim counts as claimed: no session yet, so 401.
    assert_eq!(
        rig.auth.authorize(None, 0).unwrap_err(),
        ApiError::Unauthorized
    );
    // No PIN check runs while a PIN write is pending.
    let e = rig.begin_login("482916").unwrap_err();
    assert_eq!((e.status(), e.retry_after_s()), (429, Some(1)));
    assert_eq!(rig.finish(true), Ok(()));
    assert_eq!(
        rig.auth.authorize(None, 0).unwrap_err(),
        ApiError::Unauthorized
    );
}

#[test]
fn a_change_while_another_runs_or_while_locked_is_429_without_hashing() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    rig.set_pin(&pin_body("739105", Some("482916")), Some(&t))
        .unwrap();
    let body = pin_body("000000", Some("482916"));
    assert_eq!(
        rig.set_pin(&body, Some(&t)),
        Err(ApiError::LockedOut { retry_after_s: 1 })
    );
    assert_eq!(rig.finish(true), Ok(()));
    let t = rig.login("739105").unwrap();
    for _ in 0..5 {
        assert_eq!(rig.login("111111"), Err(ApiError::WrongPin));
    }
    let e = rig.set_pin(&body, Some(&t)).unwrap_err();
    assert_eq!(
        (e.status(), e.code(), e.retry_after_s()),
        (429, "locked_out", Some(30))
    );
    assert!(rig.nothing_staged());
}

#[test]
fn secrets_never_appear_in_debug_or_errors() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    let token = std::string::String::from_utf8(t[7..].to_vec()).unwrap();
    rig.set_pin(&pin_body("739105", Some("482916")), Some(&t))
        .unwrap();
    let mut seen = Vec::new();
    loop {
        seen.push(format!("{:?}", rig.auth));
        let poll = rig.auth.poll_pin(rig.now_ms, 300);
        seen.push(format!("{poll:?}"));
        match poll {
            PinPoll::Stage(c) => {
                let r = rig.config.stage_credentials(c);
                rig.auth.staged(r);
            }
            PinPoll::Done(_, r) => {
                assert_eq!(r, Ok(()));
                break;
            }
            PinPoll::Idle => rig.flash(true),
            PinPoll::Yield => {}
        }
    }
    let salt = format!("{:?}", rig.random);
    for s in &seen {
        for secret in ["482916", "739105", token.as_str()] {
            assert!(!s.contains(secret), "{s}");
        }
        assert!(!s.contains(&format!("[{salt}, {salt}")), "{s}");
    }
    assert!(seen.iter().any(|s| s.contains("Stage")));
}

#[test]
fn pin_errors_have_their_contract_status_and_code() {
    let cases = [
        (ApiError::WrongPin, 401, "wrong_pin"),
        (ApiError::PinNotSet, 409, "pin_not_set"),
        (ApiError::PinAlreadySet, 409, "pin_already_set"),
        (ApiError::RecoveryRequired, 409, "recovery_required"),
        (ApiError::LockedOut { retry_after_s: 7 }, 429, "locked_out"),
        (ApiError::Busy, 503, "busy"),
        (ApiError::StorageError, 503, "storage_error"),
    ];
    for (e, status, code) in cases {
        assert_eq!((e.status(), e.code()), (status, code));
        assert_eq!(e.retry_after_s().is_some(), status == 429);
    }
}

// ---- interleaved claims, changes and logins ----

/// New PINs are drawn from the first two; the third is only ever a wrong guess.
const PINS: [&str; 3] = ["482916", "739105", "000000"];

#[derive(Clone, Copy, Debug)]
enum Start {
    Fresh,
    /// Claimed with `PINS[0]`, one session open.
    Claimed,
    /// Commissioned, credentials lost.
    Recovery,
}

#[derive(Clone, Debug)]
enum Op {
    /// `token` and the login `index` pick among the open ones, modulo their count.
    SetPin {
        token: Option<usize>,
        current: Option<usize>,
        new: usize,
    },
    Login(usize),
    StepLogin {
        index: usize,
        iterations: u32,
    },
    /// A login client disconnects mid-hash.
    DropLogin,
    /// One poll of the PIN write.
    Poll(u32),
    /// One flash-writer turn.
    Flash(bool),
    /// Polls and flash turns until the PIN write ends (or 8 rounds).
    Drive(bool),
    Tick(u64),
}

/// One iteration, part of a hash, or all of it.
fn iterations() -> impl Strategy<Value = u32> {
    prop_oneof![Just(1u32), Just(400), Just(u32::MAX)]
}

/// Mostly a PIN that may be stored, sometimes one never stored.
fn guess() -> impl Strategy<Value = usize> {
    prop_oneof![4 => 0usize..2, 1 => Just(2usize)]
}

fn flash_ok() -> impl Strategy<Value = bool> {
    prop_oneof![3 => Just(true), 1 => Just(false)]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (proptest::option::weighted(0.8, 0usize..3), proptest::option::weighted(0.8, guess()), 0usize..2)
            .prop_map(|(token, current, new)| Op::SetPin { token, current, new }),
        3 => guess().prop_map(Op::Login),
        3 => (0usize..3, iterations()).prop_map(|(index, iterations)| Op::StepLogin { index, iterations }),
        1 => Just(Op::DropLogin),
        2 => iterations().prop_map(Op::Poll),
        2 => flash_ok().prop_map(Op::Flash),
        2 => flash_ok().prop_map(Op::Drive),
        2 => (0u64..12_000).prop_map(Op::Tick),
    ]
}

fn start() -> impl Strategy<Value = Start> {
    prop_oneof![4 => Just(Start::Fresh), 5 => Just(Start::Claimed), 1 => Just(Start::Recovery)]
}

struct PendingWrite {
    ticket: PinTicket,
    /// A change: its current PIN and its lockout attempt.
    change: Option<(usize, u32)>,
    new: usize,
}

/// What the test expects, kept apart from the code under test, plus the open client state.
#[derive(Default)]
struct Model {
    recovery: bool,
    pin: Option<usize>,
    pending: Option<PendingWrite>,
    claims_stored: u32,
    /// The live lockout attempt: start and id.
    live: Option<(u64, u32)>,
    failures: u32,
    next_id: u32,
    matches_since_revoke: u32,
    tokens: Vec<Vec<u8>>,
    /// Open logins: verification, whether its PIN was right at admission, attempt id.
    logins: Vec<(Verification, bool, u32)>,
}

impl Model {
    /// A `Lockout::begin` call: a slot older than the lease is taken over and counts.
    fn begin(&mut self, now_ms: u64) -> u32 {
        if let Some((start, _)) = self.live {
            if now_ms.saturating_sub(start) > LEASE_MS {
                self.live = None;
                self.failures += 1;
            }
        }
        self.next_id += 1;
        self.next_id
    }

    fn set_pin(
        &mut self,
        rig: &mut Rig,
        token: Option<usize>,
        current: Option<usize>,
        new: usize,
    ) -> Result<(), TestCaseError> {
        let now = rig.now_ms;
        let header = token
            .and_then(|i| self.tokens.get(i % self.tokens.len().max(1)))
            .cloned();
        let body = pin_body(PINS[new], current.map(|c| PINS[c]));
        let r = rig.set_pin(&body, header.as_deref());
        if self.recovery {
            prop_assert_eq!(r, Err(ApiError::RecoveryRequired));
        } else if self.pin.is_none() && self.pending.is_some() {
            // Pending: 409. Stored but its outcome not yet collected: claimed, so 401 (no
            // session can exist yet).
            prop_assert!(
                matches!(r, Err(ApiError::PinAlreadySet | ApiError::Unauthorized)),
                "a second claim got {:?}",
                r
            );
        } else if self.pin.is_none() {
            // An unclaimed unit takes the claim; `current_pin` is ignored.
            let ticket = r.unwrap();
            self.pending = Some(PendingWrite {
                ticket,
                change: None,
                new,
            });
        } else if header.is_none() {
            prop_assert_eq!(r, Err(ApiError::Unauthorized));
        } else if r == Err(ApiError::Unauthorized) {
            // An evicted, revoked or expired session: refused before the lockout.
        } else if self.pending.is_some() {
            prop_assert_eq!(r, Err(ApiError::LockedOut { retry_after_s: 1 }));
        } else {
            // A session's change on a claimed unit: the only path to the lockout here.
            let id = self.begin(now);
            match r {
                Ok(ticket) => {
                    let Some(current) = current else {
                        return Err(TestCaseError::fail("a change without current_pin"));
                    };
                    self.live = Some((now, id));
                    self.pending = Some(PendingWrite {
                        ticket,
                        change: Some((current, id)),
                        new,
                    });
                }
                Err(ApiError::InvalidBody) => {
                    prop_assert!(current.is_none());
                    self.live = None;
                }
                Err(ApiError::LockedOut { .. }) => {}
                other => prop_assert!(false, "unexpected {:?}", other),
            }
        }
        Ok(())
    }

    fn login(&mut self, rig: &mut Rig, pin: usize) -> Result<(), TestCaseError> {
        let now = rig.now_ms;
        let r = rig.begin_login(PINS[pin]);
        if self.recovery {
            prop_assert_eq!(r.unwrap_err(), ApiError::RecoveryRequired);
        } else if self.pending.is_some() {
            prop_assert_eq!(r.unwrap_err(), ApiError::LockedOut { retry_after_s: 1 });
        } else if self.pin.is_none() {
            prop_assert_eq!(r.unwrap_err(), ApiError::PinNotSet);
        } else {
            let id = self.begin(now);
            match r {
                Ok(v) => {
                    self.live = Some((now, id));
                    if self.logins.len() == 3 {
                        drop(self.logins.remove(0)); // that client went away
                    }
                    self.logins.push((v, self.pin == Some(pin), id));
                }
                Err(ApiError::LockedOut { .. }) => {}
                Err(e) => prop_assert!(false, "unexpected {:?}", e),
            }
        }
        Ok(())
    }

    fn step_login(
        &mut self,
        rig: &mut Rig,
        index: usize,
        iterations: u32,
    ) -> Result<(), TestCaseError> {
        if self.logins.is_empty() {
            return Ok(());
        }
        let (v, right, id) = self.logins.remove(index % self.logins.len());
        let owner = self.live.map(|(_, live)| live) == Some(id);
        match rig.step_login(v, iterations) {
            LoginStep::Pending(v) => self.logins.push((v, right, id)),
            LoginStep::Session(header) => {
                prop_assert!(owner && right, "session without a matched PIN");
                self.live = None;
                self.failures = 0;
                self.matches_since_revoke += 1;
                self.tokens.push(header);
                if self.tokens.len() > 3 {
                    self.tokens.remove(0);
                }
            }
            LoginStep::Wrong if owner => {
                prop_assert!(!right, "the right PIN was refused");
                self.live = None;
                self.failures += 1;
            }
            // Taken over: counted at the takeover.
            LoginStep::Wrong => {}
        }
        Ok(())
    }

    /// One poll; returns whether the write ended.
    fn poll(&mut self, rig: &mut Rig, iterations: u32) -> Result<bool, TestCaseError> {
        let Some((ticket, result)) = rig.poll(iterations) else {
            return Ok(false);
        };
        let Some(p) = self.pending.take() else {
            return Err(TestCaseError::fail("an outcome without a write"));
        };
        prop_assert_eq!(ticket, p.ticket);
        match p.change {
            // No `begin` runs while a write is pending, so a change's attempt is never taken
            // over: its verdict is its own.
            Some((current, id)) => {
                prop_assert_eq!(self.live.map(|(_, l)| l), Some(id));
                self.live = None;
                if result == Err(ApiError::WrongPin) {
                    prop_assert!(
                        self.pin != Some(current),
                        "the right current PIN was refused"
                    );
                    self.failures += 1;
                } else {
                    prop_assert_eq!(self.pin, Some(current), "a change with a wrong current PIN");
                    self.failures = 0;
                }
            }
            None => prop_assert!(self.pin.is_none(), "a claim on a claimed unit"),
        }
        match result {
            Ok(()) => {
                if p.change.is_none() {
                    self.claims_stored += 1;
                } else {
                    self.matches_since_revoke = 0;
                    for t in &self.tokens {
                        prop_assert!(rig.auth.authorize(Some(t), rig.now_ms).is_err());
                    }
                    self.tokens.clear();
                }
                self.pin = Some(p.new);
            }
            Err(ApiError::WrongPin | ApiError::StorageError) => {}
            Err(e) => prop_assert!(false, "unexpected {:?}", e),
        }
        Ok(true)
    }

    fn check(&self, rig: &mut Rig) -> Result<(), TestCaseError> {
        prop_assert!(self.claims_stored <= 1, "two claims succeeded");
        if self.matches_since_revoke == 0 {
            prop_assert!(
                rig.auth.sessions_mut().is_empty(),
                "session without a matched PIN"
            );
        }
        if self.recovery {
            prop_assert_eq!(rig.config.pin_status(), PinStatus::RecoveryRequired);
            prop_assert!(
                rig.config.poll_write(rig.now_ms).is_none(),
                "a write while recovery is required"
            );
        } else if self.pending.is_none() {
            prop_assert_eq!(
                rig.auth.lockout_mut().failures(),
                self.failures,
                "a wrong PIN went uncounted"
            );
            let want = if self.pin.is_some() {
                PinStatus::Claimed
            } else {
                PinStatus::Unclaimed
            };
            prop_assert_eq!(rig.auth.pin_status(), want);
            prop_assert_eq!(rig.config.pin_status(), want);
        }
        Ok(())
    }
}

fn run(start: Start, ops: Vec<Op>) -> Result<(), TestCaseError> {
    let mut m = Model::default();
    let mut rig = match start {
        Start::Fresh => Rig::fresh(),
        Start::Recovery => {
            m.recovery = true;
            Rig::lost_credentials()
        }
        Start::Claimed => {
            let mut rig = Rig::claimed(PINS[0]);
            m.pin = Some(0);
            m.claims_stored = 1;
            m.tokens.push(rig.login(PINS[0]).unwrap());
            m.matches_since_revoke = 1;
            rig
        }
    };
    for op in ops {
        match op {
            Op::SetPin {
                token,
                current,
                new,
            } => m.set_pin(&mut rig, token, current, new)?,
            Op::Login(pin) => m.login(&mut rig, pin)?,
            Op::StepLogin { index, iterations } => m.step_login(&mut rig, index, iterations)?,
            Op::DropLogin => drop(m.logins.pop()),
            Op::Poll(iterations) => {
                m.poll(&mut rig, iterations)?;
            }
            Op::Flash(ok) => rig.flash(ok),
            Op::Drive(ok) => {
                for _ in 0..8 {
                    if m.poll(&mut rig, u32::MAX)? {
                        break;
                    }
                    rig.flash(ok);
                }
            }
            Op::Tick(ms) => rig.now_ms += ms,
        }
        m.check(&mut rig)?;
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// At most one claim succeeds, a claimed unit never takes a claim, every wrong PIN is
    /// counted, and no session exists without a matched PIN.
    #[test]
    fn interleaved_claims_changes_and_logins(
        start in start(),
        ops in proptest::collection::vec(op(), 0..40),
    ) {
        run(start, ops)?;
    }
}
