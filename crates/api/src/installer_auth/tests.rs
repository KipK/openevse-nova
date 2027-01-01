//! `/auth/pin`, the PIN-state answers and the login admission (task 4.4), L1. The firmware glue
//! is played by [`Rig`]: requests go through the real router, credentials through the real
//! `config` manager and its flash-writer loop.

use std::format;
use std::vec::Vec;

use config::{
    encode, validate_installer, ConfigManager, OpResult, Record, RecordKey, Step as WriterStep,
};
use proptest::prelude::*;

use super::*;
use crate::guard::HostPolicy;
use crate::input_report::{self, InputReport};
use crate::lockout::LEASE_MS;
use crate::mqtt::dispatch::ReadingCells;
use crate::pin::STEP_ITERATIONS;
use crate::queue::Slots;
use crate::route::{dispatch, Call, Request};
use rapi::link::SafetyCheck;
use rapi::{DisplayType, ServiceLevel};

const POLICY: HostPolicy = HostPolicy {
    hostname: "nova-a1b2c3",
    ipv4: &[],
    extra_host_names: &[],
};
const COMMAND: InstallerCommand = InstallerCommand::SetCableDetection(true);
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
        query: &[],
        websocket_upgrade: false,
        body: body.as_bytes(),
    }
}

pub(crate) fn pin_body(new: &str, current: Option<&str>) -> std::string::String {
    match current {
        Some(c) => format!(r#"{{"new_pin":"{new}","current_pin":"{c}"}}"#),
        None => format!(r#"{{"new_pin":"{new}"}}"#),
    }
}

fn access_body(open_pages: &[&str], pin: &str) -> std::string::String {
    format!(r#"{{"open_pages":{open_pages:?},"current_pin":"{pin}"}}"#)
}

#[allow(clippy::large_enum_variant)] // test-only, short-lived
enum Stepped {
    Pending(Login),
    /// The `Authorization` header of the new session.
    Session(Vec<u8>),
    Wrong,
}

/// The firmware around one [`InstallerAuth`]: the router, the RNG, the clock and the config
/// manager's flash-writer loop.
pub(crate) struct Rig {
    pub(crate) auth: InstallerAuth,
    config: ConfigManager,
    pub(crate) now_ms: u64,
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

    pub(crate) fn fresh() -> Self {
        Self::new(ConfigManager::load(&[], [1, 2, 3]))
    }

    /// Commissioned (installer record present), credentials record missing.
    pub(crate) fn lost_credentials() -> Self {
        let installer = encode(&Record::Installer(validate_installer(32000, 1).unwrap())).unwrap();
        Self::new(ConfigManager::load(
            &[(RecordKey::Installer, &installer)],
            [1, 2, 3],
        ))
    }

    pub(crate) fn claimed(pin: &str) -> Self {
        let mut rig = Self::fresh();
        rig.set_pin(&pin_body(pin, None), None).unwrap();
        assert_eq!(rig.finish(true), Ok(()));
        rig
    }

    /// No input token was issued: [`crate::input_report`] refuses every report.
    pub(crate) fn report(
        &self,
        report: InputReport<'_>,
        authorization: Option<&[u8]>,
    ) -> Result<(), ApiError> {
        let (cells, slots) = (ReadingCells::new(), Slots::new());
        let admitted = cells.revisions();
        input_report::accept(
            &self.config,
            &slots,
            &cells,
            report.read(authorization),
            admitted,
            self.now_ms,
        )
    }

    fn random(&mut self) -> [u8; 16] {
        self.random = self.random.wrapping_add(1);
        [self.random; 16]
    }

    pub(crate) fn set_pin(
        &mut self,
        body: &str,
        authorization: Option<&[u8]>,
    ) -> Result<PinTicket, ApiError> {
        let req = request("/api/v1/auth/pin", body, authorization);
        let Call::SetPin(gated) = dispatch(&POLICY, &req)? else {
            panic!("not the PIN route");
        };
        let salt = self.random();
        self.auth
            .set_pin(gated, req.authorization, self.now_ms, salt, ITERATIONS)
    }

    fn set_access(
        &mut self,
        body: &str,
        authorization: Option<&[u8]>,
    ) -> Result<PinTicket, ApiError> {
        let req = put_request("PUT", "/api/v1/installer/access", body, authorization);
        let Call::SetAccess(gated) = dispatch(&POLICY, &req)? else {
            panic!("not the access route");
        };
        self.auth.set_access(gated, req.authorization, self.now_ms)
    }

    /// Opens `pages` and closes the others, as the installer does: a session for it, ended after.
    pub(crate) fn choose_open_pages(&mut self, pages: Pages, pin: &str) {
        let token = self.login(pin).unwrap();
        let names: Vec<_> = pages.names().collect();
        self.set_access(&access_body(&names, pin), Some(&token))
            .unwrap();
        assert_eq!(self.finish(true), Ok(()));
        self.auth.logout(Some(&token), self.now_ms).unwrap();
    }

    pub(crate) fn begin_login(&mut self, pin: &str) -> Result<Login, ApiError> {
        let body = format!(r#"{{"pin":"{pin}"}}"#);
        let req = request("/api/v1/auth/login", &body, None);
        let Call::Login(gated) = dispatch(&POLICY, &req)? else {
            panic!("not the login route");
        };
        self.auth.begin_login(gated, self.now_ms)
    }

    /// One step of a login; a match opens a session and yields its `Authorization` header.
    fn step_login(&mut self, login: Login, iterations: u32) -> Stepped {
        let random = self.random();
        match self
            .auth
            .step_login(login, iterations, self.now_ms, || random)
        {
            Ok(LoginStep::Pending(login)) => Stepped::Pending(login),
            Ok(LoginStep::Session(token)) => {
                Stepped::Session(format!("Bearer {}", token.as_str()).into_bytes())
            }
            Err(e) => {
                assert_eq!(e, ApiError::WrongPin);
                Stepped::Wrong
            }
        }
    }

    pub(crate) fn login(&mut self, pin: &str) -> Result<Vec<u8>, ApiError> {
        let mut login = self.begin_login(pin)?;
        loop {
            match self.step_login(login, STEP_ITERATIONS) {
                Stepped::Session(header) => return Ok(header),
                Stepped::Pending(next) => login = next,
                Stepped::Wrong => return Err(ApiError::WrongPin),
            }
        }
    }

    /// A whole factory-reset PIN check, the request through the real router.
    fn reset_check(
        &mut self,
        pin: &str,
        authorization: Option<&[u8]>,
        reset_running: bool,
    ) -> Result<(), ApiError> {
        let body = format!(r#"{{"confirm":"factory-reset","current_pin":"{pin}"}}"#);
        let req = request("/api/v1/installer/factory-reset", &body, authorization);
        let Call::FactoryReset(gated) = dispatch(&POLICY, &req)? else {
            panic!("not the factory-reset route");
        };
        let mut check =
            self.auth
                .begin_factory_reset(gated, authorization, self.now_ms, reset_running)?;
        loop {
            match self
                .auth
                .step_pin_check(check, STEP_ITERATIONS, self.now_ms)?
            {
                PinCheckStep::Pending(next) => check = next,
                PinCheckStep::Matched(_) => return Ok(()),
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
            Some(config::Step::History(op)) => panic!("no history here: {op:?}"),
            Some(config::Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
            Some(WriterStep::Run(op)) => {
                if let Some(c) = self
                    .config
                    .done(self.now_ms, op.key(), OpResult::unlatched(ok))
                {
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
    // The default choice already: no page opens with the claim.
    assert_eq!(rig.auth.open_pages(), Pages::DEFAULT);
    let second = rig.set_pin(&pin_body("739105", None), None).unwrap_err();
    assert_eq!((second.status(), second.code()), (409, "pin_already_set"));
    // Hashed and staged, the write in progress: still refused, the body unread.
    assert!(rig.poll(u32::MAX).is_none());
    assert_eq!(rig.set_pin("{", None), Err(ApiError::PinAlreadySet));
    assert_eq!(rig.auth.open_pages(), Pages::DEFAULT);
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
    assert_eq!(rig.auth.lockout.failures(), 0);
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
    assert_eq!(rig.auth.lockout.failures(), 1);
    assert!(rig.nothing_staged());
    // The PIN is unchanged and the session lives on.
    assert!(rig
        .auth
        .authorize(Access::SESSION, Some(&token), rig.now_ms)
        .is_ok());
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
        rig.auth.authorize(Access::SESSION, None, 0).unwrap_err(),
        ApiError::RecoveryRequired
    );
    assert!(rig.auth.lockout.begin(0).is_ok());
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
            rig.auth.authorize(Access::SESSION, Some(t), 1).unwrap_err(),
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
    assert!(rig.auth.authorize(Access::SESSION, Some(&t), 1).is_ok());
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
    // A missing `current_pin` is 400 even when the new PIN is also invalid (400 before 422).
    for body in [
        pin_body("739105", None),
        pin_body("4829", None),
        pin_body("739105", Some(&"1".repeat(33))),
    ] {
        assert_eq!(rig.set_pin(&body, Some(&t)), Err(ApiError::InvalidBody));
    }
    // An invalid new PIN is 422, before the current PIN is checked: a wrong one is not counted.
    let length = ApiError::InvalidField {
        field: "new_pin",
        min: Some(6),
        max: Some(32),
    };
    let character = ApiError::InvalidField {
        field: "new_pin",
        min: None,
        max: None,
    };
    for (new, current, want) in [
        ("4829", "482916", length),
        ("4829", "000000", length),
        ("123456é", "000000", character),
    ] {
        let body = pin_body(new, Some(current));
        assert_eq!(rig.set_pin(&body, Some(&t)), Err(want));
    }
    assert_eq!(rig.auth.lockout.failures(), 0);
    // The slot is free at once, not after the lease.
    assert!(rig.login("482916").is_ok());
}

#[test]
fn an_over_long_login_pin_is_400_and_does_not_count() {
    let mut rig = Rig::claimed("482916");
    let long = "1".repeat(33);
    assert_eq!(rig.begin_login(&long).unwrap_err(), ApiError::InvalidBody);
    assert_eq!(rig.auth.lockout.failures(), 0);
    assert!(rig.login("482916").is_ok());
}

#[test]
fn installer_routes_answer_pin_not_set_until_claimed() {
    let mut rig = Rig::fresh();
    let e = rig.auth.authorize(Access::SESSION, None, 0).unwrap_err();
    assert_eq!((e.status(), e.code()), (409, "pin_not_set"));
    assert_eq!(rig.begin_login("482916").unwrap_err(), ApiError::PinNotSet);
    rig.set_pin(&pin_body("482916", None), None).unwrap();
    // A pending claim counts as claimed: no session yet, so 401.
    assert_eq!(
        rig.auth.authorize(Access::SESSION, None, 0).unwrap_err(),
        ApiError::Unauthorized
    );
    // No PIN check runs while a PIN write is pending.
    let e = rig.begin_login("482916").unwrap_err();
    assert_eq!((e.status(), e.retry_after_s()), (429, Some(1)));
    assert_eq!(rig.finish(true), Ok(()));
    assert_eq!(
        rig.auth.authorize(Access::SESSION, None, 0).unwrap_err(),
        ApiError::Unauthorized
    );
}

/// Change `m3-cable-current-detection`: a grant only for a live session, refused like the
/// resources in every other case.
#[test]
fn a_grant_needs_what_the_installer_routes_need() {
    use crate::auth::GRANT_TTL_MS;
    use crate::session::IDLE_TIMEOUT_S;

    let refused = |rig: &mut Rig, header: Option<&[u8]>, now_ms: u64| {
        let e = rig.auth.grant(COMMAND, header, now_ms).unwrap_err();
        assert_eq!(
            rig.auth
                .authorize(Access::SESSION, header, now_ms)
                .unwrap_err(),
            e
        );
        e
    };
    let mut rig = Rig::fresh();
    assert_eq!(refused(&mut rig, None, 0), ApiError::PinNotSet);
    let mut rig = Rig::lost_credentials();
    assert_eq!(refused(&mut rig, None, 0), ApiError::RecoveryRequired);

    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    let now = rig.now_ms;
    let unknown = b"Bearer 00000000000000000000000000000000";
    assert_eq!(refused(&mut rig, None, now), ApiError::Unauthorized);
    let e = refused(&mut rig, Some(unknown), now);
    assert_eq!(e, ApiError::Unauthorized);

    // A grant does not keep the session alive: it ends at its idle time all the same.
    let end = now + u64::from(IDLE_TIMEOUT_S) * 1000;
    let grant = rig.auth.grant(COMMAND, Some(&t), end).unwrap();
    assert_eq!(grant.grant().expires_ms(), end + GRANT_TTL_MS);
    let e = refused(&mut rig, Some(&t), end + 1);
    assert_eq!(e, ApiError::Unauthorized);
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

#[test]
fn scenario_pin_too_short_on_a_claim_takes_no_claim() {
    let mut rig = Rig::fresh();
    let e = rig.set_pin(&pin_body("4829", None), None).unwrap_err();
    assert_eq!((e.status(), e.code()), (422, "invalid_field"));
    assert_eq!(rig.auth.pin_status(), PinStatus::Unclaimed);
    assert!(rig.nothing_staged());
}

#[test]
fn a_refused_stage_ends_the_write_with_503_busy() {
    let mut rig = Rig::fresh();
    rig.set_pin(&pin_body("482916", None), None).unwrap();
    let PinPoll::Stage(credentials) = rig.auth.poll_pin(0, u32::MAX) else {
        panic!("stage expected");
    };
    // A factory reset started meanwhile: the manager refuses the job.
    rig.config.factory_reset(0);
    let result = rig.config.stage_credentials(credentials);
    assert_eq!(result, Err(StageError::Resetting));
    rig.auth.staged(result);
    let Some((_, Err(e))) = rig.poll(1) else {
        panic!("the write should end");
    };
    assert_eq!((e.status(), e.code()), (503, "busy"));
    assert_eq!(rig.auth.pin_status(), PinStatus::Unclaimed);
}

#[test]
fn a_recovery_refusal_from_the_manager_is_adopted() {
    let mut rig = Rig::fresh();
    rig.set_pin(&pin_body("482916", None), None).unwrap();
    assert!(matches!(rig.auth.poll_pin(0, u32::MAX), PinPoll::Stage(_)));
    rig.auth.staged(Err(StageError::RecoveryRequired));
    assert_eq!(rig.poll(1).unwrap().1, Err(ApiError::RecoveryRequired));
    assert_eq!(rig.auth.pin_status(), PinStatus::RecoveryRequired);
}

#[test]
fn foreign_completions_are_ignored() {
    let mut rig = Rig::fresh();
    // No write: nothing to complete.
    rig.auth.completed(Completion::CredentialsStored);
    assert_eq!(rig.auth.pin_status(), PinStatus::Unclaimed);
    rig.set_pin(&pin_body("482916", None), None).unwrap();
    // Still hashing: a credentials completion is not this write's.
    assert!(matches!(rig.auth.poll_pin(0, 1), PinPoll::Yield));
    rig.auth.completed(Completion::CredentialsStored);
    assert!(matches!(rig.auth.pin, Pin::Unclaimed));
    assert!(matches!(rig.auth.poll_pin(0, u32::MAX), PinPoll::Stage(_)));
    // Writing: completions of other records change nothing.
    for c in [
        Completion::UserStored,
        Completion::SystemStored,
        Completion::Erased(RecordKey::Credentials),
    ] {
        rig.auth.completed(c);
        assert!(matches!(rig.auth.poll_pin(0, 1), PinPoll::Idle));
    }
    assert!(matches!(rig.auth.pin, Pin::Unclaimed));
    rig.auth.completed(Completion::CredentialsStored);
    assert_eq!(rig.poll(1).unwrap().1, Ok(()));
}

#[test]
fn a_factory_reset_pin_check_counts_and_follows_the_pin_state() {
    assert_eq!(
        Rig::fresh().reset_check("482916", None, false),
        Err(ApiError::PinNotSet)
    );
    assert_eq!(
        Rig::lost_credentials().reset_check("482916", None, false),
        Err(ApiError::RecoveryRequired)
    );
    let mut rig = Rig::claimed("482916");
    assert_eq!(
        rig.reset_check("482916", None, false),
        Err(ApiError::Unauthorized)
    );
    let t = rig.login("482916").unwrap();
    assert_eq!(
        rig.reset_check("000000", Some(&t), false),
        Err(ApiError::WrongPin)
    );
    assert_eq!(rig.auth.lockout.failures(), 1);
    // A reset already running: 503 after the body, no hash, nothing counted, slot freed.
    assert_eq!(
        rig.reset_check("000000", Some(&t), true),
        Err(ApiError::Busy)
    );
    assert_eq!(rig.auth.lockout.failures(), 1);
    assert_eq!(rig.reset_check("482916", Some(&t), false), Ok(()));
    assert_eq!(rig.auth.lockout.failures(), 0);
    // A PIN check opens no session: logging out the only one leaves none.
    rig.auth.logout(Some(&t), rig.now_ms).unwrap();
    assert!(rig.auth.sessions.is_empty());
    let t = rig.login("482916").unwrap();
    rig.set_pin(&pin_body("739105", Some("482916")), Some(&t))
        .unwrap();
    assert_eq!(
        rig.reset_check("482916", Some(&t), false),
        Err(ApiError::LockedOut { retry_after_s: 1 })
    );
    assert_eq!(rig.finish(true), Ok(()));
    // The change revoked the session.
    assert_eq!(
        rig.reset_check("739105", Some(&t), false),
        Err(ApiError::Unauthorized)
    );
    let t = rig.login("739105").unwrap();
    assert_eq!(
        rig.reset_check("482916", Some(&t), false),
        Err(ApiError::WrongPin)
    );
    assert_eq!(rig.reset_check("739105", Some(&t), false), Ok(()));
}

#[test]
fn logout_ends_only_the_named_session() {
    let mut rig = Rig::claimed("482916");
    let a = rig.login("482916").unwrap();
    let b = rig.login("482916").unwrap();
    assert_eq!(rig.auth.logout(Some(&a), 1), Ok(()));
    assert_eq!(rig.auth.logout(Some(&a), 2), Err(ApiError::Unauthorized));
    assert_eq!(
        rig.auth
            .authorize(Access::SESSION, Some(&a), 3)
            .unwrap_err(),
        ApiError::Unauthorized
    );
    assert!(rig.auth.authorize(Access::SESSION, Some(&b), 3).is_ok());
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

/// The session table as the spec defines it (D11): 2 slots, idle 600 s, absolute 3600 s, a
/// new login evicts the oldest, a use refreshes the idle timer.
#[derive(Default)]
struct SessionModel {
    /// Header, created, last used.
    slots: [Option<(Vec<u8>, u64, u64)>; 2],
}

impl SessionModel {
    fn expire(&mut self, now: u64) {
        for slot in &mut self.slots {
            if let Some((_, created, last)) = slot {
                if now - *last > 600_000 || now - *created > 3_600_000 {
                    *slot = None;
                }
            }
        }
    }

    fn login(&mut self, header: Vec<u8>, now: u64) {
        self.expire(now);
        let index = match self.slots.iter().position(Option::is_none) {
            Some(i) => i,
            None => (0..2)
                .min_by_key(|&i| self.slots[i].as_ref().map_or(0, |s| s.1))
                .unwrap(),
        };
        self.slots[index] = Some((header, now, now));
    }

    /// Whether `header` names a live session; refreshes it if so.
    fn authorize(&mut self, header: &[u8], now: u64) -> bool {
        self.expire(now);
        for slot in self.slots.iter_mut().flatten() {
            if slot.0 == header {
                slot.2 = now;
                return true;
            }
        }
        false
    }
}

/// What the test expects, kept apart from the code under test, plus the open client state.
#[derive(Default)]
struct Model {
    sessions: SessionModel,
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
    logins: Vec<(Login, bool, u32)>,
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
            let want = if rig.config.pin_status() == PinStatus::Claimed {
                ApiError::Unauthorized
            } else {
                ApiError::PinAlreadySet
            };
            prop_assert_eq!(r, Err(want), "a second claim");
        } else if self.pin.is_none() {
            // An unclaimed unit takes the claim; `current_pin` is ignored.
            let ticket = r.unwrap();
            self.pending = Some(PendingWrite {
                ticket,
                change: None,
                new,
            });
        } else if !header
            .as_deref()
            .is_some_and(|h| self.sessions.authorize(h, now))
        {
            // No header, or an evicted, revoked or expired session: refused before the lockout.
            prop_assert_eq!(r, Err(ApiError::Unauthorized));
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
            Stepped::Pending(v) => self.logins.push((v, right, id)),
            Stepped::Session(header) => {
                prop_assert!(owner && right, "session without a matched PIN");
                self.live = None;
                self.failures = 0;
                self.matches_since_revoke += 1;
                self.sessions.login(header.clone(), rig.now_ms);
                self.tokens.push(header);
                if self.tokens.len() > 3 {
                    self.tokens.remove(0);
                }
            }
            Stepped::Wrong if owner => {
                prop_assert!(!right, "the right PIN was refused");
                self.live = None;
                self.failures += 1;
            }
            // Taken over: counted at the takeover.
            Stepped::Wrong => {}
        }
        Ok(())
    }

    /// One flash-writer turn. A change stored by it revokes every session at once, before its
    /// outcome is collected: seen as new credentials in the manager.
    fn flash(&mut self, rig: &mut Rig, ok: bool) {
        let hash = |rig: &Rig| rig.config.credentials().map(|c| c.installer_pin.hash);
        let before = hash(rig);
        rig.flash(ok);
        let changed = before.is_some() && hash(rig) != before;
        if changed && self.pending.as_ref().is_some_and(|p| p.change.is_some()) {
            self.sessions = SessionModel::default();
        }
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
                    self.sessions = SessionModel::default();
                    for t in &self.tokens {
                        prop_assert!(rig
                            .auth
                            .authorize(Access::SESSION, Some(t), rig.now_ms)
                            .is_err());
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
                rig.auth.sessions.is_empty(),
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
                rig.auth.lockout.failures(),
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
            let header = rig.login(PINS[0]).unwrap();
            m.sessions.login(header.clone(), rig.now_ms);
            m.tokens.push(header);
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
            Op::Flash(ok) => m.flash(&mut rig, ok),
            Op::Drive(ok) => {
                for _ in 0..8 {
                    if m.poll(&mut rig, u32::MAX)? {
                        break;
                    }
                    m.flash(&mut rig, ok);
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

// --- Hashing outside the lock (firmware task 5.6, design D3 and D5) ----------------------------

fn iterations_run() -> u32 {
    crate::pin::ITERATIONS_RUN.with(|c| c.get())
}

impl Rig {
    /// A login the firmware's way (`auth.rs`): each turn `settle_login` first (the verdict, or the
    /// liveness check; it must hash nothing), then one step of the hash on the caller's own `Login`.
    fn login_outside(&mut self, pin: &str) -> Result<Vec<u8>, ApiError> {
        let mut login = self.begin_login(pin)?;
        loop {
            let random = self.random();
            let before = iterations_run();
            let step = self.auth.settle_login(login, self.now_ms, || random);
            assert_eq!(iterations_run(), before, "settle_login hashed");
            match step? {
                LoginStep::Pending(mut next) => {
                    next.hash(STEP_ITERATIONS);
                    login = next;
                }
                LoginStep::Session(token) => {
                    return Ok(format!("Bearer {}", token.as_str()).into_bytes());
                }
            }
        }
    }

    /// The PIN write the firmware's way: `take_pin_work` and the stage hash nothing, the work is
    /// hashed while it is out, then given back.
    fn finish_outside(&mut self, flash_ok: bool) -> Result<(), ApiError> {
        for _ in 0..100 {
            let before = iterations_run();
            let taken = self.auth.take_pin_work(self.now_ms);
            assert_eq!(iterations_run(), before, "take_pin_work hashed");
            match taken {
                Ok(mut work) => {
                    // While the work is out the write is still pending.
                    assert_eq!(self.auth.pin_status(), PinStatus::Claimed);
                    assert!(matches!(
                        self.auth.take_pin_work(self.now_ms),
                        Err(PinPoll::Idle)
                    ));
                    work.hash(STEP_ITERATIONS);
                    self.auth.put_pin_work(work);
                }
                Err(PinPoll::Stage(credentials)) => {
                    let result = self.config.stage_credentials(credentials);
                    self.auth.staged(result);
                }
                Err(PinPoll::Done(_, result)) => return result,
                Err(PinPoll::Idle | PinPoll::Yield) => self.flash(flash_ok),
            }
        }
        panic!("the PIN write never ended");
    }
}

#[test]
fn scenario_login_hashed_outside_the_lock() {
    let mut rig = Rig::claimed("482916");
    let header = rig.login_outside("482916").unwrap();
    assert!(rig
        .auth
        .authorize(Access::SESSION, Some(&header), rig.now_ms)
        .is_ok());
    // Wrong PINs are counted the same way: the 5th locks, the 6th gets 429 without a hash.
    for _ in 0..5 {
        assert_eq!(rig.login_outside("000000"), Err(ApiError::WrongPin));
    }
    let before = iterations_run();
    assert_eq!(
        rig.login_outside("482916"),
        Err(ApiError::LockedOut { retry_after_s: 30 })
    );
    assert_eq!(iterations_run(), before);
}

#[test]
fn a_login_taken_over_outside_the_lock_stops_hashing() {
    let mut rig = Rig::claimed("482916");
    // The firmware's order (`auth.rs`): settle, then one step, then yield.
    let login = rig.begin_login("482916").unwrap();
    let random = rig.random();
    let Ok(LoginStep::Pending(mut login)) = rig.auth.settle_login(login, rig.now_ms, || random)
    else {
        panic!("a fresh login is pending");
    };
    // One short step (the rig's records have 1000 iterations, a whole `STEP_ITERATIONS`).
    assert!(!login.hash(1));
    // During the yield the lease ends and a second login takes the slot over, counting the first
    // as a failure.
    rig.now_ms += LEASE_MS + 1;
    let second = rig.begin_login("482916").unwrap();
    // The first login's next turn settles before it hashes: 401 with no further iteration.
    let before = iterations_run();
    let random = rig.random();
    assert!(matches!(
        rig.auth.settle_login(login, rig.now_ms, || random),
        Err(ApiError::WrongPin)
    ));
    assert_eq!(iterations_run(), before, "a taken-over login hashed again");
    let Stepped::Session(header) = rig.step_login(second, u32::MAX) else {
        panic!("the live login did not finish");
    };
    assert!(rig
        .auth
        .authorize(Access::SESSION, Some(&header), rig.now_ms)
        .is_ok());
}

#[test]
fn scenario_claim_and_change_hashed_outside_the_lock() {
    let mut rig = Rig::fresh();
    rig.set_pin(&pin_body("482916", None), None).unwrap();
    assert_eq!(rig.finish_outside(true), Ok(()));
    assert_eq!(rig.config.pin_status(), PinStatus::Claimed);
    let header = rig.login_outside("482916").unwrap();
    // A change with a wrong current PIN ends the write with 401 and counts.
    rig.set_pin(&pin_body("135790", Some("000000")), Some(&header))
        .unwrap();
    assert_eq!(rig.finish_outside(true), Err(ApiError::WrongPin));
    // A right one stores the new PIN and revokes the session.
    rig.set_pin(&pin_body("135790", Some("482916")), Some(&header))
        .unwrap();
    assert_eq!(rig.finish_outside(true), Ok(()));
    assert_eq!(
        rig.auth
            .authorize(Access::SESSION, Some(&header), rig.now_ms)
            .unwrap_err(),
        ApiError::Unauthorized
    );
    assert!(rig.login_outside("135790").is_ok());
}

#[test]
fn a_pin_check_hashed_outside_the_lock_settles_without_hashing() {
    let mut rig = Rig::claimed("482916");
    let header = rig.login("482916").unwrap();
    let body = r#"{"confirm":"factory-reset","current_pin":"482916"}"#;
    let req = request("/api/v1/installer/factory-reset", body, Some(&header));
    let Ok(Call::FactoryReset(gated)) = dispatch(&POLICY, &req) else {
        panic!("not the factory-reset route");
    };
    let mut check = rig
        .auth
        .begin_factory_reset(gated, Some(&header), rig.now_ms, false)
        .unwrap();
    loop {
        check.hash(STEP_ITERATIONS);
        let before = iterations_run();
        let step = rig.auth.settle_pin_check(check, rig.now_ms).unwrap();
        assert_eq!(iterations_run(), before);
        match step {
            PinCheckStep::Pending(next) => check = next,
            PinCheckStep::Matched(_) => break,
        }
    }
}

// --- The factory reset's flow, settled under the lock and hashed outside it (firmware task 5.7) ---

/// A snapshot for the flow's PIN phase, which does not read it.
fn idle_snapshot(now_ms: u64) -> crate::state::Snapshot {
    use evse_core::charger::{Charger, ChargerConfig, UserSettings};
    let cfg = ChargerConfig::new(32_000);
    crate::state::Snapshot::read(&Charger::new(cfg, UserSettings::defaults(&cfg)), now_ms)
}

/// `ResetFlow::begin` with the real router, the way `firmware/esp32/src/reset_path.rs` calls it.
fn begin_reset<'s>(
    rig: &mut Rig,
    slots: &'s crate::queue::Slots,
    header: &[u8],
) -> Result<crate::reset::ResetFlow<'s>, ApiError> {
    let body = r#"{"confirm":"factory-reset","current_pin":"482916"}"#;
    let req = request("/api/v1/installer/factory-reset", body, Some(header));
    let Call::FactoryReset(gated) = dispatch(&POLICY, &req)? else {
        panic!("not the factory-reset route");
    };
    crate::reset::ResetFlow::begin(&mut rig.auth, gated, Some(header), rig.now_ms, slots)
}

#[test]
fn a_reset_flow_settled_under_the_lock_hashes_nothing() {
    use crate::queue::{Latch, Slots};
    use crate::reset::Progress;
    use evse_core::charger::{Command, Mode};

    let mut rig = Rig::claimed("482916");
    let header = rig.login("482916").unwrap();
    let slots = Slots::new();
    let mut flow = begin_reset(&mut rig, &slots, &header).unwrap();
    let snapshot = idle_snapshot(rig.now_ms);
    let mut steps = 0;
    let queued = loop {
        let before = iterations_run();
        let progress = flow.settle(&mut rig.auth, &snapshot, rig.now_ms).unwrap();
        assert_eq!(iterations_run(), before, "settle hashed");
        match progress {
            Progress::Yield => {
                assert!(flow.hash(STEP_ITERATIONS), "still checking the PIN");
                steps += 1;
            }
            Progress::Send(queued) => break queued,
            Progress::Accepted(_) => panic!("accepted before the Off"),
        }
    };
    assert!(steps >= 1, "the hash ran outside `settle`");
    assert_eq!(queued.command, Command::SetMode(Mode::Off));
    assert_eq!(slots.latch(), Latch::Pausing);
    // Past the PIN phase there is nothing to hash: the glue waits for the charger instead.
    assert!(!flow.hash(STEP_ITERATIONS));
    drop(flow);
    assert_eq!(
        slots.latch(),
        Latch::Open,
        "a dropped flow releases the latch"
    );
}

#[test]
fn a_reset_flow_taken_over_stops_hashing() {
    use crate::queue::{Latch, Slots};
    use crate::reset::Progress;

    let mut rig = Rig::claimed("482916");
    let header = rig.login("482916").unwrap();
    let slots = Slots::new();
    let mut flow = begin_reset(&mut rig, &slots, &header).unwrap();
    let snapshot = idle_snapshot(rig.now_ms);
    assert!(matches!(
        flow.settle(&mut rig.auth, &snapshot, rig.now_ms),
        Ok(Progress::Yield)
    ));
    assert!(flow.hash(1));
    // During the yield the lease ends and a login takes the lockout slot over.
    rig.now_ms += LEASE_MS + 1;
    let login = rig.begin_login("482916").unwrap();
    let before = iterations_run();
    assert_eq!(
        flow.settle(&mut rig.auth, &snapshot, rig.now_ms)
            .unwrap_err(),
        ApiError::WrongPin
    );
    assert_eq!(iterations_run(), before, "a taken-over check hashed again");
    assert_eq!(slots.latch(), Latch::Open, "nothing latched");
    drop(login);
}

// --- Step-up PIN of the firmware upload (`m1-ota` task 2.6), virtual clock ---

/// Standard base64 with padding, as a client builds the `Nova-Installer-Pin` header.
pub(crate) fn b64(bytes: &[u8]) -> Vec<u8> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (u32::from(b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]);
            } else {
                out.push(b'=');
            }
        }
    }
    out
}

impl Rig {
    /// A whole step-up PIN check of an upload, the admission always passing: the refusal, or
    /// `Ok` once the PIN matched.
    fn firmware_pin_check(
        &mut self,
        authorization: Option<&[u8]>,
        pin_header: Option<&[u8]>,
    ) -> Result<(), ApiError> {
        let (check, ()) =
            self.auth
                .begin_firmware_update(authorization, pin_header, self.now_ms, || Ok(()))?;
        let UploadCheck::Pin(mut check) = check else {
            panic!("the Firmware page is open");
        };
        loop {
            match self
                .auth
                .step_pin_check(check, STEP_ITERATIONS, self.now_ms)?
            {
                PinCheckStep::Pending(next) => check = next,
                PinCheckStep::Matched(_) => return Ok(()),
            }
        }
    }
}

#[test]
fn scenario_valid_session_without_the_pin() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    let before = iterations_run();
    assert_eq!(
        rig.firmware_pin_check(Some(&t), None),
        Err(ApiError::PinRequired)
    );
    assert_eq!(rig.auth.lockout.failures(), 0, "no failed attempt counted");
    assert_eq!(iterations_run(), before, "nothing was hashed");
    // The lockout slot was freed: the next check starts at once.
    assert_eq!(
        rig.firmware_pin_check(Some(&t), Some(&b64(b"482916"))),
        Ok(())
    );
}

#[test]
fn a_malformed_pin_header_is_pin_required_and_counts_nothing() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    let too_long = [b'A'; 48];
    let not_base64 = b"4829!6==".as_slice();
    let thirty_three = b64(&[b'1'; 33]);
    for header in [
        b"".as_slice(),
        not_base64,
        b"NDgyOTE2".get(..7).unwrap(),
        &too_long,
        &thirty_three,
    ] {
        assert_eq!(
            rig.firmware_pin_check(Some(&t), Some(header)),
            Err(ApiError::PinRequired),
            "{header:?}"
        );
    }
    assert_eq!(rig.auth.lockout.failures(), 0);
}

#[test]
fn scenario_wrong_pin() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    assert_eq!(
        rig.firmware_pin_check(Some(&t), Some(&b64(b"000000"))),
        Err(ApiError::WrongPin)
    );
    assert_eq!(
        rig.auth.lockout.failures(),
        1,
        "one counted failure in the login lockout"
    );
}

#[test]
fn a_pin_with_edge_spaces_matches_through_base64() {
    // A header parser strips a leading or trailing space, which is why the PIN is base64.
    let mut rig = Rig::claimed(" 48291 ");
    let t = rig.login(" 48291 ").unwrap();
    assert_eq!(
        rig.firmware_pin_check(Some(&t), Some(&b64(b" 48291 "))),
        Ok(())
    );
    assert_eq!(
        rig.firmware_pin_check(Some(&t), Some(&b64(b"48291"))),
        Err(ApiError::WrongPin)
    );
}

#[test]
fn scenario_lockout_shared_with_login() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    // Failed logins put the PIN into lockout.
    let retry_after_s = loop {
        match rig.login("000000") {
            Err(ApiError::WrongPin) => {}
            Err(ApiError::LockedOut { retry_after_s }) => break retry_after_s,
            other => panic!("unexpected {other:?}"),
        }
    };
    assert!(retry_after_s >= 1);
    let before = iterations_run();
    assert_eq!(
        rig.firmware_pin_check(Some(&t), Some(&b64(b"482916"))),
        Err(ApiError::LockedOut { retry_after_s }),
        "the right PIN is refused during the lockout"
    );
    assert_eq!(iterations_run(), before, "no hash during the lockout");
    // Virtual clock: past the lockout the right PIN is accepted and the count resets.
    rig.now_ms += u64::from(retry_after_s) * 1000 + 1;
    assert_eq!(
        rig.firmware_pin_check(Some(&t), Some(&b64(b"482916"))),
        Ok(())
    );
    assert_eq!(rig.auth.lockout.failures(), 0);
}

#[test]
fn a_wrong_step_up_pin_counts_toward_the_login_lockout() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    let mut refused_at = None;
    for i in 0..10 {
        match rig.firmware_pin_check(Some(&t), Some(&b64(b"000000"))) {
            Err(ApiError::WrongPin) => {}
            Err(ApiError::LockedOut { .. }) => {
                refused_at = Some(i);
                break;
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(refused_at.is_some(), "uploads fill the same lockout");
    assert!(matches!(
        rig.login("482916"),
        Err(ApiError::LockedOut { .. })
    ));
}

#[test]
fn an_admission_refusal_frees_the_lockout_slot_and_counts_nothing() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    let refused =
        rig.auth
            .begin_firmware_update::<()>(Some(&t), Some(&b64(b"482916")), rig.now_ms, || {
                Err(ApiError::OtaUnavailable)
            });
    assert_eq!(refused.unwrap_err(), ApiError::OtaUnavailable);
    assert_eq!(rig.auth.lockout.failures(), 0);
    assert_eq!(
        rig.firmware_pin_check(Some(&t), Some(&b64(b"482916"))),
        Ok(())
    );
    // The PIN state and the session come before the admission, and the PIN header after it.
    let mut ran = false;
    let refused = rig.auth.begin_firmware_update(None, None, rig.now_ms, || {
        ran = true;
        Ok(())
    });
    assert_eq!(refused.unwrap_err(), ApiError::Unauthorized);
    assert!(!ran);
    assert_eq!(
        Rig::fresh()
            .auth
            .begin_firmware_update(Some(&t), None, 0, || Ok(()))
            .unwrap_err(),
        ApiError::PinNotSet
    );
}

// ---- the console option and the console command route (`m1-debug-console` 3.2) ------------

use crate::console::{ConsoleCause, ConsoleChange, Refusal};
use rapi::ConsoleCommand;

fn put_request<'a>(
    method: &'a str,
    path: &'a str,
    body: &'a str,
    authorization: Option<&'a [u8]>,
) -> Request<'a> {
    Request {
        method: method.as_bytes(),
        ..request(path, body, authorization)
    }
}

impl Rig {
    fn put_console(&mut self, on: bool, authorization: Option<&[u8]>) -> Result<bool, ApiError> {
        let body = format!(r#"{{"rapi_console":{on}}}"#);
        let req = put_request("PUT", "/api/v1/installer/console", &body, authorization);
        let Call::PutConsole(gated) = dispatch(&POLICY, &req)? else {
            panic!("not the console route");
        };
        self.auth.put_console(gated, authorization, self.now_ms)
    }

    fn console_body(
        &mut self,
        body: &str,
        authorization: Option<&[u8]>,
    ) -> Result<ConsoleCommand, ApiError> {
        let req = put_request(
            "POST",
            "/api/v1/installer/console/rapi",
            body,
            authorization,
        );
        let Call::ConsoleRapi(gated) = dispatch(&POLICY, &req)? else {
            panic!("not the console command route");
        };
        self.auth
            .begin_console_command(gated, authorization, self.now_ms)
    }

    fn console_command(
        &mut self,
        text: &str,
        authorization: Option<&[u8]>,
    ) -> Result<ConsoleCommand, ApiError> {
        self.console_body(&format!(r#"{{"command":"{text}"}}"#), authorization)
    }

    fn changes(&mut self) -> Vec<(bool, ConsoleCause)> {
        let mut out = Vec::new();
        while let Some(ConsoleChange { on, cause }) = self.auth.take_console_change() {
            out.push((on, cause));
        }
        out
    }
}

#[test]
fn scenario_option_needs_a_session() {
    let mut rig = Rig::claimed("482916");
    let forged = b"Bearer 0123456789abcdef0123456789abcdef".as_slice();
    for header in [None, Some(forged)] {
        let e = rig.put_console(true, header).unwrap_err();
        assert_eq!((e.status(), e.code()), (401, "unauthorized"));
        assert!(!rig.auth.rapi_console());
    }
    assert!(rig.changes().is_empty());
    // An unclaimed unit answers 409 like every installer route.
    let mut fresh = Rig::fresh();
    assert_eq!(fresh.put_console(true, None), Err(ApiError::PinNotSet));
}

#[test]
fn the_option_is_off_at_the_start_and_a_session_turns_it_on_and_off() {
    let mut rig = Rig::claimed("482916");
    assert!(!rig.auth.rapi_console());
    let h = rig.login("482916").unwrap();
    assert_eq!(rig.put_console(true, Some(&h)), Ok(true));
    assert!(rig.auth.rapi_console());
    // The same value again is not a change.
    assert_eq!(rig.put_console(true, Some(&h)), Ok(true));
    assert_eq!(rig.put_console(false, Some(&h)), Ok(false));
    assert_eq!(
        rig.changes(),
        [
            (true, ConsoleCause::Installer),
            (false, ConsoleCause::Installer)
        ]
    );
}

#[test]
fn scenario_command_refused_when_the_option_is_off() {
    let mut rig = Rig::claimed("482916");
    let h = rig.login("482916").unwrap();
    let e = rig.console_command("$GE", Some(&h)).unwrap_err();
    assert_eq!((e.status(), e.code()), (409, "console_disabled"));
    // The option is judged before the text: a command that would not parse is the same 409.
    let e = rig.console_command("123456 hello", Some(&h)).unwrap_err();
    assert_eq!(e, ApiError::ConsoleDisabled);
    // The body is checked before the option: a wrong shape is 400.
    let e = rig.console_body(r#"{"cmd":"$GE"}"#, Some(&h)).unwrap_err();
    assert_eq!((e.status(), e.code()), (400, "invalid_body"));
}

#[test]
fn scenario_command_without_a_session() {
    let mut rig = Rig::claimed("482916");
    let h = rig.login("482916").unwrap();
    rig.put_console(true, Some(&h)).unwrap();
    let forged = b"Bearer 0123456789abcdef0123456789abcdef".as_slice();
    for header in [None, Some(forged)] {
        // Access control comes before the body and the option.
        for body in [r#"{"command":"$GE"}"#, "not json"] {
            let e = rig.console_body(body, header).unwrap_err();
            assert_eq!((e.status(), e.code()), (401, "unauthorized"), "{body}");
        }
    }
    assert_eq!(
        rig.console_command("$GE", Some(&h)).unwrap(),
        ConsoleCommand::parse(b"$GE").unwrap()
    );
}

#[test]
fn scenario_forbidden_command_refused_even_when_enabled() {
    let mut rig = Rig::claimed("482916");
    let h = rig.login("482916").unwrap();
    rig.put_console(true, Some(&h)).unwrap();
    let e = rig.console_command("$FF G 0", Some(&h)).unwrap_err();
    assert_eq!(e, ApiError::CommandRefused(Refusal::Forbidden(None)));
    assert_eq!((e.status(), e.code()), (422, "command_refused"));
    // A refusal of each parse class, with its status.
    for (text, reason) in [
        ("$SV 230000", "managed"),
        ("$S0 1", "unmanaged"),
        ("$T0", "unsupported"),
        ("$GE  x", "invalid"),
        ("", "invalid"),
    ] {
        let e = rig.console_command(text, Some(&h)).unwrap_err();
        let ApiError::CommandRefused(r) = e else {
            panic!("{text}: {e:?}");
        };
        assert_eq!((e.status(), r.reason()), (422, reason), "{text}");
    }
    // The persistent `$SC` carries the hint to write the volatile one.
    let e = rig.console_command("$SC 16", Some(&h)).unwrap_err();
    assert!(matches!(
        e,
        ApiError::CommandRefused(Refusal::Forbidden(Some(_)))
    ));
}

#[test]
fn refused_console_command_shows_only_a_command_code() {
    let mut rig = Rig::claimed("482916");
    let h = rig.login("482916").unwrap();
    let begin = |rig: &mut Rig, text: &str, authorization: Option<&[u8]>| {
        let body = format!(r#"{{"command":"{text}"}}"#);
        let req = put_request(
            "POST",
            "/api/v1/installer/console/rapi",
            &body,
            authorization,
        );
        let Call::ConsoleRapi(gated) = dispatch(&POLICY, &req).unwrap() else {
            panic!("not the console command route");
        };
        rig.auth
            .begin_console_command_shown(gated, authorization, rig.now_ms)
    };
    // No session: refused like any installer route, nothing for the log.
    let r = begin(&mut rig, "$GE", None).unwrap_err();
    assert_eq!((r.error.status(), r.shown), (401, None));
    // Option off: logged without any of the typed text.
    let r = begin(&mut rig, "123456 hello", Some(&h)).unwrap_err();
    assert_eq!(r.error, ApiError::ConsoleDisabled);
    assert_eq!(r.shown.as_deref(), Some(""));
    rig.put_console(true, Some(&h)).unwrap();
    // Parse refusals: the command code at most, never the rest.
    let r = begin(&mut rig, "123456 hello", Some(&h)).unwrap_err();
    assert_eq!(r.shown.as_deref(), Some(""));
    let r = begin(&mut rig, "$FF G 0", Some(&h)).unwrap_err();
    assert_eq!(r.shown.as_deref(), Some("$FF"));
    assert_eq!(
        begin(&mut rig, "$ge", Some(&h)),
        Ok(ConsoleCommand::parse(b"$GE").unwrap())
    );
}

#[test]
fn scenario_option_cleared_with_the_last_session() {
    // Logout.
    let mut rig = Rig::claimed("482916");
    let h = rig.login("482916").unwrap();
    rig.put_console(true, Some(&h)).unwrap();
    rig.auth.logout(Some(&h), rig.now_ms).unwrap();
    assert!(!rig.auth.rapi_console(), "off with the last session");
    let h2 = rig.login("482916").unwrap();
    assert!(!rig.auth.rapi_console(), "a new session finds it off");
    assert_eq!(
        rig.changes(),
        [
            (true, ConsoleCause::Installer),
            (false, ConsoleCause::LastSessionEnded)
        ],
        "the log shows both changes"
    );
    let e = rig.console_command("$GE", Some(&h2)).unwrap_err();
    assert_eq!(e, ApiError::ConsoleDisabled);

    // Idle expiry: the entry is still in the table when the next login comes.
    let mut rig = Rig::claimed("482916");
    let h = rig.login("482916").unwrap();
    rig.put_console(true, Some(&h)).unwrap();
    rig.now_ms += 601_000;
    rig.login("482916").unwrap();
    assert!(!rig.auth.rapi_console(), "cleared before the new session");
    assert_eq!(
        rig.changes(),
        [
            (true, ConsoleCause::Installer),
            (false, ConsoleCause::LastSessionEnded)
        ]
    );
}

#[test]
fn a_session_that_expired_but_is_still_in_the_table_is_not_live() {
    // By idle time: no request touched the table since, so the entry is still there.
    let mut rig = Rig::claimed("482916");
    let h = rig.login("482916").unwrap();
    rig.put_console(true, Some(&h)).unwrap();
    rig.now_ms += 600_000;
    rig.auth.console_supervise(rig.now_ms);
    assert!(
        rig.auth.rapi_console(),
        "idle for exactly 600 s is still live"
    );
    rig.now_ms += 1_000;
    assert!(!rig.auth.sessions.is_empty(), "still in the table");
    rig.auth.console_supervise(rig.now_ms);
    assert!(!rig.auth.rapi_console(), "the supervisor tick clears it");

    // By absolute time, with activity all along.
    let mut rig = Rig::claimed("482916");
    let h = rig.login("482916").unwrap();
    rig.put_console(true, Some(&h)).unwrap();
    for _ in 0..7 {
        rig.now_ms += 500_000;
        rig.auth
            .authorize(Access::SESSION, Some(&h), rig.now_ms)
            .unwrap_or_else(|_| panic!("live"));
        if rig.now_ms > 3_600_000 {
            break;
        }
    }
    // The 7th lookup at 3 500 000 ms is the last that finds it; the table still holds the entry
    // when the clock passes the absolute bound.
    rig.now_ms = 3_601_000;
    assert!(!rig.auth.sessions.is_empty());
    assert!(rig.auth.rapi_console());
    assert!(rig.console_command("$GE", Some(&h)).is_err());
    assert!(
        !rig.auth.rapi_console(),
        "every console request checks liveness"
    );

    // Another live session keeps the option on.
    let mut rig = Rig::claimed("482916");
    let a = rig.login("482916").unwrap();
    rig.now_ms += 400_000;
    let b = rig.login("482916").unwrap();
    rig.put_console(true, Some(&a)).unwrap();
    rig.now_ms += 300_000;
    rig.auth.console_supervise(rig.now_ms);
    assert!(rig.auth.rapi_console(), "b is live although a expired");
    assert!(rig.console_command("$GE", Some(&b)).is_ok());
}

#[test]
fn scenario_option_cleared_by_a_pin_change() {
    let mut rig = Rig::claimed("482916");
    let h = rig.login("482916").unwrap();
    rig.put_console(true, Some(&h)).unwrap();
    rig.set_pin(&pin_body("739105", Some("482916")), Some(&h))
        .unwrap();
    // Accepted, not stored yet: nothing changed.
    assert!(rig.auth.rapi_console());
    assert_eq!(rig.finish(true), Ok(()));
    assert!(!rig.auth.rapi_console());
    assert_eq!(
        rig.changes(),
        [
            (true, ConsoleCause::Installer),
            (false, ConsoleCause::PinChange)
        ]
    );
}

#[test]
fn a_failed_pin_change_leaves_the_option_alone() {
    let mut rig = Rig::claimed("482916");
    let h = rig.login("482916").unwrap();
    rig.put_console(true, Some(&h)).unwrap();
    rig.set_pin(&pin_body("739105", Some("482916")), Some(&h))
        .unwrap();
    assert_eq!(rig.finish(false), Err(ApiError::StorageError));
    assert!(rig.auth.rapi_console(), "the session is still live");
}

#[test]
fn a_factory_reset_clears_the_option() {
    let mut rig = Rig::claimed("482916");
    let h = rig.login("482916").unwrap();
    rig.put_console(true, Some(&h)).unwrap();
    rig.reset_check("482916", Some(&h), false).unwrap();
    rig.auth.factory_reset_accepted();
    assert!(!rig.auth.rapi_console());
    assert_eq!(
        rig.changes(),
        [
            (true, ConsoleCause::Installer),
            (false, ConsoleCause::FactoryReset)
        ]
    );
}

// ---- redaction (`m1-debug-console` 3.3, design D7 (2)) --------------------------------------

/// Every type that carries a secret, built with known secret bytes and formatted with `{:?}`:
/// none of the bytes appears. Replacing any one `Debug` impl by a derive makes this fail (the
/// check of the task: `Token`, `Secret`, `Text`, `PinRecord`, `SystemConfig` and `Request`
/// were each tried).
#[test]
fn every_redacting_type_shows_none_of_its_secret_bytes() {
    use crate::dto::{
        ConsoleRapiRequest, FactoryResetRequest, InputTokenRequest, InstallerApPasswordUpdate,
        LoginRequest, PinRequest, WifiJoinRequest,
    };
    use config::{Credentials, PinRecord, Provisioning, Secret, SystemInput};

    const PIN: &str = "482916";
    const NEW_PIN: &str = "739105";
    const PSK: &str = "wifi-psk-9f3c2a71";
    const AP_PSK: &str = "ap-psk-5d8e41b6";
    const TYPED: &str = "hello-secret-text";

    let mut rig = Rig::claimed(PIN);
    let header = rig.login(PIN).unwrap();
    let token = std::string::String::from_utf8(header[7..].to_vec()).unwrap();
    let mut shown: Vec<std::string::String> = Vec::new();

    // Bytes that would show as decimal numbers in a derived `Debug` of an array.
    let record = PinRecord {
        alg: 1,
        iterations: 1000,
        salt: [0xAB; 16],
        hash: [0xCD; 32],
    };
    shown.push(format!("{record:?}"));
    shown.push(format!(
        "{:?}",
        Credentials {
            installer_pin: record.clone(),
            open_pages: Pages::DEFAULT,
        }
    ));
    let secret = Secret::<63>::from_bytes(PSK.as_bytes()).unwrap();
    shown.push(format!("{secret:?}"));
    shown.push(format!(
        "{:?}",
        Provisioning {
            ap_psk: Secret::from_bytes(AP_PSK.as_bytes()).unwrap()
        }
    ));
    let system = config::validate_system(&SystemInput {
        nominal_voltage_mv: 230_000,
        hostname: "nova-a1b2c3",
        wifi_ssid: "home",
        wifi_psk: PSK,
        sntp_server: "pool.ntp.org",
        extra_host_names: &[],
    })
    .unwrap();
    shown.push(format!("{system:?}"));
    // The session table, the whole authorizer and the token itself.
    shown.push(format!("{:?}", rig.auth));
    let mut sessions = Sessions::new();
    let t = sessions.login(crate::lockout::PinMatched::for_tests(), [0x5A; 16], 0);
    shown.push(format!("{t:?} {sessions:?}"));
    let t_text = std::string::String::from(t.as_str());

    // The request bodies, as parsed and as routed.
    let bodies = [
        (format!(r#"{{"pin":"{PIN}"}}"#)),
        (format!(r#"{{"new_pin":"{NEW_PIN}","current_pin":"{PIN}"}}"#)),
        (format!(r#"{{"confirm":"factory-reset","current_pin":"{PIN}"}}"#)),
        (format!(r#"{{"ap_psk":"{AP_PSK}"}}"#)),
        (format!(r#"{{"command":"{TYPED}"}}"#)),
        (format!(r#"{{"wifi_ssid":"home","wifi_psk":"{PSK}"}}"#)),
        (format!(r#"{{"action":"issue","current_pin":"{PIN}"}}"#)),
    ];
    shown.push(format!(
        "{:?}",
        crate::route::parse::<LoginRequest>(bodies[0].as_bytes()).unwrap()
    ));
    shown.push(format!(
        "{:?}",
        crate::route::parse::<PinRequest>(bodies[1].as_bytes()).unwrap()
    ));
    shown.push(format!(
        "{:?}",
        crate::route::parse::<FactoryResetRequest>(bodies[2].as_bytes()).unwrap()
    ));
    shown.push(format!(
        "{:?}",
        crate::route::parse::<InstallerApPasswordUpdate>(bodies[3].as_bytes()).unwrap()
    ));
    shown.push(format!(
        "{:?}",
        crate::route::parse::<ConsoleRapiRequest>(bodies[4].as_bytes()).unwrap()
    ));
    shown.push(format!(
        "{:?}",
        crate::route::parse::<WifiJoinRequest>(bodies[5].as_bytes()).unwrap()
    ));
    shown.push(format!(
        "{:?}",
        crate::route::parse::<InputTokenRequest>(bodies[6].as_bytes()).unwrap()
    ));
    for (path, body) in [
        ("/api/v1/auth/login", &bodies[0]),
        ("/api/v1/auth/pin", &bodies[1]),
        ("/api/v1/installer/factory-reset", &bodies[2]),
        ("/api/v1/installer/ap-password", &bodies[3]),
        ("/api/v1/installer/console/rapi", &bodies[4]),
        ("/api/v1/installer/wifi-join", &bodies[5]),
        ("/api/v1/installer/input-token", &bodies[6]),
    ] {
        let method = if path.ends_with("ap-password") {
            "PUT"
        } else {
            "POST"
        };
        let req = put_request(method, path, body, Some(&header));
        shown.push(format!("{req:?}"));
        shown.push(format!("{:?}", dispatch(&POLICY, &req).unwrap()));
    }

    let secrets = [
        PIN,
        NEW_PIN,
        PSK,
        AP_PSK,
        TYPED,
        token.as_str(),
        t_text.as_str(),
        // Decimal renderings of the record's salt and hash bytes in a derived `Debug`.
        "171, 171",
        "205, 205",
        "90, 90",
    ];
    for text in &shown {
        for secret in secrets {
            assert!(!text.contains(secret), "{secret} in {text}");
            // A derived `Debug` of a byte buffer prints numbers: "119, 105, 102, ...".
            let bytes = &secret.as_bytes()[..secret.len().min(6)];
            if bytes.len() == 6 {
                let numbers = format!("{bytes:?}");
                let numbers = &numbers[1..numbers.len() - 1];
                assert!(!text.contains(numbers), "{secret} as numbers in {text}");
            }
        }
    }
    assert!(shown.len() > 20);
}

#[test]
fn scenario_text_typed_into_the_command_box() {
    use crate::console::shown;
    // A refused command shows only a command code, never the typed text.
    assert_eq!(shown(b"123456 hello").as_str(), "");
    assert_eq!(shown(b"hello world").as_str(), "");
    assert_eq!(shown(b"$FF G 0").as_str(), "$FF");
    assert_eq!(shown(b"$SC 16").as_str(), "$SC");
    assert_eq!(shown(b"SC 16 secret").as_str(), "SC");
    assert_eq!(shown(b"$XY my-pin-482916").as_str(), "$XY");
    assert_eq!(shown(b"$FP 0 0 hi there").as_str(), "$FP 0 0 hi there");
    assert_eq!(shown(b"$FP 0 0 hello-secret-text-too-long").as_str(), "$FP");
    assert_eq!(
        shown(b"  $fd  ").as_str(),
        "$FD",
        "canonical form of a parsed command"
    );
    assert_eq!(shown(b"$GE\x00\xff").as_str(), "");
    assert_eq!(shown(b"").as_str(), "");
    // The same input through the route: the refusal carries no text.
    let mut rig = Rig::claimed("482916");
    let h = rig.login("482916").unwrap();
    rig.put_console(true, Some(&h)).unwrap();
    let e = rig.console_command("123456 hello", Some(&h)).unwrap_err();
    assert_eq!(e, ApiError::CommandRefused(Refusal::Unsupported));
    let mut buf = [0u8; crate::render::ERROR_BUF];
    let reply = crate::render::error(e, &mut buf).unwrap();
    let body = std::str::from_utf8(&buf[..reply.len]).unwrap();
    assert_eq!(
        body,
        r#"{"error":{"code":"command_refused","reason":"unsupported"}}"#
    );
}

proptest! {
    /// Whatever is typed, what the open log may show is a canonical command or a command code,
    /// never more than the three bytes of a code, and never a byte of the input that is not one.
    #[test]
    fn what_the_log_shows_of_a_typed_command_is_bounded(
        input in proptest::collection::vec(any::<u8>(), 0..80)
    ) {
        let shown = crate::console::shown(&input);
        match ConsoleCommand::parse(&input) {
            Ok(command) => prop_assert_eq!(Some(shown.clone()), command.canonical()),
            Err(_) => {
                let s = shown.as_str();
                prop_assert!(s.is_empty() || (s.len() <= 3 && s.bytes().all(|b| b == b'$' || b.is_ascii_uppercase() || b.is_ascii_digit())));
            }
        }
    }
}

// ---- the open pages (`m3-settings-by-subject` 2.3 and 2.4, D5, D6, D8) -----------------------

const BUSY: ApiError = ApiError::LockedOut { retry_after_s: 1 };

impl Rig {
    /// The choice in force, in the record in flash and after a restart.
    fn assert_open(&self, want: Pages) {
        assert_eq!(self.auth.open_pages(), want, "in force");
        let stored = self.config.credentials().map(|c| c.open_pages);
        assert_eq!(stored, Some(want), "stored");
        let restarted = InstallerAuth::from_config(&self.config);
        assert_eq!(restarted.open_pages(), want, "after a restart");
    }

    fn is_live(&mut self, token: &[u8]) -> bool {
        self.auth
            .authorize(Access::SESSION, Some(token), self.now_ms)
            .is_ok()
    }
}

#[test]
fn a_choice_applies_once_stored_and_ends_no_session() {
    let mut rig = Rig::claimed("482916");
    rig.assert_open(Pages::SCHEDULE);
    let a = rig.login("482916").unwrap();
    let b = rig.login("482916").unwrap();
    rig.set_access(&access_body(&["solar", "firmware"], "482916"), Some(&a))
        .unwrap();
    // Hashed and staged: the old choice until the flash says so.
    assert!(rig.poll(u32::MAX).is_none());
    rig.assert_open(Pages::SCHEDULE);
    assert_eq!(rig.finish(true), Ok(()));
    let chosen = Pages::SOLAR.with(Pages::FIRMWARE);
    rig.assert_open(chosen);
    assert!(rig.is_live(&a) && rig.is_live(&b));
    // The same through the work that is hashed outside the lock, as the firmware does. No page.
    rig.set_access(&access_body(&[], "482916"), Some(&b))
        .unwrap();
    assert_eq!(rig.finish_outside(true), Ok(()));
    rig.assert_open(Pages::NONE);
    assert!(rig.is_live(&a) && rig.login("482916").is_ok());
}

#[test]
fn scenario_stolen_token() {
    let mut rig = Rig::claimed("482916");
    let stolen = rig.login("482916").unwrap();
    let body = access_body(&["schedule", "firmware"], "000000");
    for failures in 1..=5 {
        rig.set_access(&body, Some(&stolen)).unwrap();
        let e = rig.finish(true).unwrap_err();
        assert_eq!((e.status(), e.code()), (401, "wrong_pin"));
        assert_eq!(rig.auth.lockout.failures(), failures);
        assert!(rig.nothing_staged());
        rig.assert_open(Pages::SCHEDULE);
    }
    // The lockout is the one of the login, and it holds with the right password too.
    let locked = ApiError::LockedOut { retry_after_s: 30 };
    let right = access_body(&["firmware"], "482916");
    let before = iterations_run();
    assert_eq!(rig.set_access(&right, Some(&stolen)), Err(locked));
    assert_eq!(rig.login("482916"), Err(locked));
    assert_eq!(iterations_run(), before, "nothing was hashed");
    // Open pages go on.
    let open = Access::pages(Pages::SCHEDULE);
    assert!(rig.auth.authorize(open, None, rig.now_ms).is_ok());
    rig.assert_open(Pages::SCHEDULE);
}

#[test]
fn a_refused_choice_counts_nothing_and_frees_the_slot() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    let no_page = ApiError::InvalidField {
        field: "open_pages",
        min: None,
        max: None,
    };
    for name in ["access", "electrical", "safety", "nothing"] {
        let body = access_body(&["solar", name], "000000");
        assert_eq!(rig.set_access(&body, Some(&t)), Err(no_page), "{name}");
    }
    let malformed = r#"{"open_pages":["solar"]}"#;
    assert_eq!(
        rig.set_access(malformed, Some(&t)),
        Err(ApiError::InvalidBody)
    );
    assert_eq!(rig.auth.lockout.failures(), 0);
    assert!(rig.nothing_staged());
    rig.assert_open(Pages::SCHEDULE);
    assert!(rig.login("482916").is_ok(), "the slot is free at once");
}

/// One slot (D6): the second is refused, in both orders, and what was accepted is all kept.
#[test]
fn scenario_two_changes_at_once() {
    for password_first in [true, false] {
        let mut rig = Rig::claimed("482916");
        let t = rig.login("482916").unwrap();
        let pin = pin_body("739105", Some("482916"));
        let access = access_body(&["solar"], "482916");
        if password_first {
            rig.set_pin(&pin, Some(&t)).unwrap();
            // While it hashes, then while it is written.
            assert_eq!(rig.set_access(&access, Some(&t)), Err(BUSY));
            while !matches!(rig.auth.write.as_ref().unwrap().phase, Phase::Writing(_)) {
                assert!(rig.poll(STEP_ITERATIONS).is_none());
                assert_eq!(rig.set_access(&access, Some(&t)), Err(BUSY));
            }
            assert_eq!(rig.finish(true), Ok(()));
            let t = rig.login("739105").unwrap();
            let access = access_body(&["solar"], "739105");
            rig.set_access(&access, Some(&t)).unwrap();
            assert_eq!(rig.finish(true), Ok(()));
        } else {
            rig.set_access(&access, Some(&t)).unwrap();
            assert_eq!(rig.set_pin(&pin, Some(&t)), Err(BUSY));
            assert!(rig.poll(u32::MAX).is_none());
            assert_eq!(rig.set_pin(&pin, Some(&t)), Err(BUSY));
            assert_eq!(rig.set_access(&access, Some(&t)), Err(BUSY));
            assert_eq!(rig.finish(true), Ok(()));
            rig.set_pin(&pin, Some(&t)).unwrap();
            assert_eq!(rig.finish(true), Ok(()));
            // Scenario "Password changed": every session is revoked, Solar is still open.
            assert!(!rig.is_live(&t));
        }
        rig.assert_open(Pages::SOLAR);
        assert_eq!(rig.login("482916"), Err(ApiError::WrongPin));
        assert!(rig.login("739105").is_ok());
    }
}

#[test]
fn a_choice_that_is_not_stored_changes_nothing() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    let body = access_body(&["firmware"], "482916");
    rig.set_access(&body, Some(&t)).unwrap();
    let e = rig.finish(false).unwrap_err();
    assert_eq!((e.status(), e.code()), (503, "storage_error"));
    rig.assert_open(Pages::SCHEDULE);
    assert!(rig.is_live(&t));

    // A factory reset holds the manager.
    rig.set_access(&body, Some(&t)).unwrap();
    rig.config.factory_reset(rig.now_ms);
    assert!(rig.poll(u32::MAX).is_none());
    assert_eq!(rig.poll(1).unwrap().1, Err(ApiError::Busy));
    assert_eq!(rig.auth.open_pages(), Pages::SCHEDULE);
}

/// Nobody waits for the ticket, and the session is gone too: the change was allowed when it began.
#[test]
fn a_choice_is_stored_without_its_client() {
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    let _ = rig
        .set_access(&access_body(&["mqtt"], "482916"), Some(&t))
        .unwrap();
    rig.auth.logout(Some(&t), rig.now_ms).unwrap();
    assert_eq!(rig.finish(true), Ok(()));
    rig.assert_open(Pages::MQTT);
}

/// D2: a request on an open page does not prolong the session of the token that it carries.
#[test]
fn an_open_page_prolongs_no_session() {
    use crate::session::IDLE_TIMEOUT_S;
    let mut rig = Rig::claimed("482916");
    let t = rig.login("482916").unwrap();
    let idle = u64::from(IDLE_TIMEOUT_S) * 1000;
    rig.now_ms += idle;
    let open = Access::pages(Pages::SCHEDULE);
    assert!(rig.auth.authorize(open, Some(&t), rig.now_ms).is_ok());
    rig.now_ms += 1;
    assert!(!rig.is_live(&t));
    // Scenario "Old token on an open page".
    assert!(rig.auth.authorize(open, Some(&t), rig.now_ms).is_ok());
}

/// The pages of each command, written apart from `access_of`; without a default arm, so that a new
/// command is added to `COMMANDS` too.
fn pages_of(command: InstallerCommand) -> &'static [&'static str] {
    match command {
        InstallerCommand::SetCurrentPersistent(_)
        | InstallerCommand::SetHardwareMax(_)
        | InstallerCommand::HeartbeatAck
        | InstallerCommand::SetCableDetection(_)
        | InstallerCommand::SetSafetyCheck(..)
        | InstallerCommand::SetServiceLevel(_)
        | InstallerCommand::ResetFaultCounters => &[],
        InstallerCommand::SetCalibration { .. } => &["energy"],
        InstallerCommand::SetDisplayType(_) => &["display"],
        InstallerCommand::RestartController => &["firmware"],
    }
}

const COMMANDS: [InstallerCommand; 13] = [
    InstallerCommand::SetCurrentPersistent(16),
    InstallerCommand::SetHardwareMax(32),
    InstallerCommand::HeartbeatAck,
    InstallerCommand::SetCableDetection(false),
    InstallerCommand::SetCableDetection(true),
    InstallerCommand::SetSafetyCheck(SafetyCheck::Ground, false),
    InstallerCommand::SetSafetyCheck(SafetyCheck::Ground, true),
    InstallerCommand::SetSafetyCheck(SafetyCheck::BootLock, false),
    InstallerCommand::SetServiceLevel(ServiceLevel::L2),
    InstallerCommand::SetCalibration {
        scale: 220,
        offset_ma: 0,
    },
    InstallerCommand::SetDisplayType(DisplayType::Monochrome),
    InstallerCommand::ResetFaultCounters,
    InstallerCommand::RestartController,
];

/// I4: whatever is open, a command without a page needs the session.
#[test]
fn an_open_page_gives_a_grant_for_its_own_commands_only() {
    for (_, page) in Pages::NAMED.into_iter().chain([("all", Pages::ALL)]) {
        let mut rig = Rig::claimed("482916");
        rig.choose_open_pages(page, "482916");
        for command in COMMANDS {
            let open = page.names().any(|name| pages_of(command).contains(&name));
            let refusal = (!open).then_some(ApiError::Unauthorized);
            for header in [None, Some(&b"Bearer 0123456789abcdef0123456789abcdef"[..])] {
                let granted = rig.auth.grant(command, header, rig.now_ms);
                assert_eq!(granted.err(), refusal, "{command:?} {page:?}");
            }
        }
        let t = rig.login("482916").unwrap();
        for command in COMMANDS {
            assert!(rig.auth.grant(command, Some(&t), rig.now_ms).is_ok());
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum AnyChange {
    Pin { current: usize, new: usize },
    Pages { current: usize, pages: Pages },
}

fn change() -> impl Strategy<Value = AnyChange> {
    let pages = proptest::sample::subsequence(Pages::NAMED.to_vec(), 0..=10)
        .prop_map(|s| s.iter().fold(Pages::NONE, |all, (_, page)| all.with(*page)));
    prop_oneof![
        (guess(), 0usize..2).prop_map(|(current, new)| AnyChange::Pin { current, new }),
        (guess(), pages).prop_map(|(current, pages)| AnyChange::Pages { current, pages }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    /// Neither change loses the other, in any order and with any failure: the password and the pages
    /// in force are the last of each that was stored, and flash says the same.
    #[test]
    fn a_change_of_the_password_or_of_the_pages_changes_nothing_else(
        changes in proptest::collection::vec((change(), 0u32..4, flash_ok()), 1..12),
    ) {
        let mut rig = Rig::claimed(PINS[0]);
        let (mut pin, mut open) = (0, Pages::SCHEDULE);
        for (change, polls, flash_ok) in changes {
            rig.now_ms += 1_000_000; // past any lockout and session
            let t = rig.login(PINS[pin]).unwrap();
            let (current, accepted) = match change {
                AnyChange::Pin { current, new } => {
                    let body = pin_body(PINS[new], Some(PINS[current]));
                    (current, rig.set_pin(&body, Some(&t)))
                }
                AnyChange::Pages { current, pages } => {
                    let names: Vec<_> = pages.names().collect();
                    (current, rig.set_access(&access_body(&names, PINS[current]), Some(&t)))
                }
            };
            prop_assert!(accepted.is_ok());
            let mut ended = None;
            for _ in 0..polls {
                ended = ended.or_else(|| rig.poll(STEP_ITERATIONS));
                if ended.is_none() {
                    prop_assert_eq!(rig.set_access(&access_body(&[], PINS[pin]), Some(&t)), Err(BUSY));
                }
            }
            let result = ended.map_or_else(|| rig.finish(flash_ok), |(_, result)| result);
            prop_assert_eq!(result.is_ok(), current == pin && flash_ok);
            if result.is_ok() {
                match change {
                    AnyChange::Pin { new, .. } => pin = new,
                    AnyChange::Pages { pages, .. } => open = pages,
                }
            }
            rig.assert_open(open);
        }
        rig.now_ms += 1_000_000;
        prop_assert!(rig.login(PINS[pin]).is_ok());
    }
}
