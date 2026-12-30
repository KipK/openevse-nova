//! `m3-http-inputs` tasks 2.1 and 2.2: the token of the HTTP reports, L1, through the [`Rig`] of
//! `installer`. [`change_with`] does what `firmware/esp32/src/token_path.rs` does. Every token here is
//! made of a repeated byte.
use api::auth::Access;
use api::error::ApiError;
use api::input_token::{authorize, change_allowed, render_status, stored_result, ShownToken};
use api::installer_auth::{PinPoll, TokenCheckStep};
use api::lockout::LEASE_MS;
use api::render::{self, ERROR_BUF};
use api::reset::restart_waits_for_input_token;
use api::route::{dispatch, Call, InstallerCall, Request};
use config::{OpResult, Pages, RecordKey};
use evse_core::charger::{Command, Mode};
use proptest::prelude::*;

use crate::contract::assert_declared;
use crate::installer::{Rig, PIN};
use crate::installer_mqtt::rig;
use crate::samples::{error_exchange, exchange, request, sample, write, Exchange, POLICY};

const PATH: &str = "/api/v1/installer/input-token";
const A: u8 = 0xa1;
const B: u8 = 0xb2;
/// SHA-256 of 32 bytes `A`, from another implementation (Python's `hashlib`).
const DIGEST_OF_A: [u8; 32] = [
    0x52, 0xfe, 0x60, 0x94, 0x74, 0x3b, 0xfd, 0x4f, 0x9b, 0xe4, 0x32, 0x1d, 0x98, 0xad, 0xc7, 0xe2,
    0x3c, 0x1a, 0xb6, 0x22, 0xb0, 0xba, 0x83, 0x0e, 0x27, 0x1d, 0x1e, 0xe1, 0xcb, 0xfd, 0x78, 0x50,
];

fn body(action: &str, pin: &str) -> String {
    format!(r#"{{"action":"{action}","current_pin":"{pin}"}}"#)
}

/// The `Authorization` of a report with the token made of `byte`.
pub fn header(byte: u8) -> Vec<u8> {
    format!("Bearer {}", format!("{byte:02x}").repeat(32)).into_bytes()
}

fn accepts(rig: &Rig, authorization: &[u8]) -> bool {
    match authorize(&rig.config, &ShownToken::new(Some(authorization))) {
        Ok(_) => true,
        Err(e) => {
            assert_eq!(e, ApiError::Unauthorized);
            false
        }
    }
}

/// From the request to the staged change; the answer to give once it is stored. `random`: the byte of
/// a new token. `meanwhile` happens while the PIN is hashed.
fn stage(
    rig: &mut Rig,
    body: &str,
    authorization: Option<&[u8]>,
    random: Option<u8>,
    meanwhile: impl FnOnce(&mut Rig),
) -> Result<Exchange, ApiError> {
    let req = Request {
        authorization,
        ..request("POST", PATH, body)
    };
    let Call::ChangeInputToken(gated) = dispatch(&POLICY, &req)? else {
        panic!("not the token route")
    };
    let (now, allowed) = (rig.now(), change_allowed(&rig.config, rig.slots));
    let random = random.map(|byte| [byte; 32]);
    let mut check = (rig.auth).begin_token_change(gated, authorization, now, random, allowed)?;
    assert_eq!(format!("{check:?}"), "TokenCheck(..)");
    check.hash(u32::MAX);
    meanwhile(rig);
    let now = rig.now();
    match rig.auth.settle_token_change(check, authorization, now)? {
        TokenCheckStep::Pending(_) => panic!("one step hashes it all"),
        TokenCheckStep::Approved(change) => {
            let shown = format!("{change:?}");
            assert!(["Issue(<redacted>)", "Revoke"].contains(&shown.as_str()));
            // The firmware gives this route a buffer of `ERROR_BUF`.
            let mut buf = [0; ERROR_BUF];
            change.render(&mut buf).expect("fits");
            let answer = exchange(|b| change.render(b));
            rig.token_results.clear();
            change.stage(&mut rig.config, rig.slots)?;
            Ok(answer)
        }
    }
}

fn change_with(
    rig: &mut Rig,
    body: &str,
    random: Option<u8>,
    flash_ok: bool,
    meanwhile: impl FnOnce(&mut Rig),
) -> Exchange {
    let session = rig.authorization();
    let staged = stage(rig, body, Some(&session), random, meanwhile);
    let answer = staged.and_then(|answer| {
        rig.flash_all(flash_ok);
        rig.token_results
            .pop()
            .expect("one verdict")
            .map(|()| answer)
    });
    let ex = answer.unwrap_or_else(error_exchange);
    assert_declared("POST", PATH, &ex);
    ex
}

pub fn change(rig: &mut Rig, action: &str, byte: u8) -> Exchange {
    change_with(rig, &body(action, PIN), Some(byte), true, |_| ())
}

pub fn issue(rig: &mut Rig, byte: u8) {
    let ex = change(rig, "issue", byte);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(accepts(rig, &header(byte)));
}

fn status(rig: &mut Rig) -> Exchange {
    let ex = rig
        .installer_call("GET", PATH, "", |rig, call, authorized| {
            let Call::Installer(InstallerCall::GetInputToken(gated), _) = call else {
                panic!("not the token status")
            };
            gated.open(authorized)?;
            let configured = rig.config.input_token_configured();
            Ok(exchange(|b| render_status(configured, b)))
        })
        .unwrap_or_else(error_exchange);
    assert_declared("GET", PATH, &ex);
    ex
}

fn assert_error(ex: &Exchange, status: u16, code: &str) {
    let want = format!(r#"{{"error":{{"code":"{code}"}}}}"#);
    assert_eq!((ex.status, ex.body.as_str()), (status, want.as_str()));
}

const CONFIGURED: &str = r#"{"configured":true}"#;
const NOT_CONFIGURED: &str = r#"{"configured":false}"#;

fn reboot(rig: &Rig) -> Rig {
    let mut rig = Rig::boot(rig.flash.clone());
    rig.config.image_confirmed();
    rig
}

#[test]
fn a_token_is_shown_once_and_only_its_digest_is_stored() {
    let mut rig = rig();
    let none = status(&mut rig);
    sample("InputTokenStatus", "none", &none);
    assert_eq!(none.body, NOT_CONFIGURED);

    let ex = change(&mut rig, "issue", A);
    sample("InputToken", "issued", &ex);
    let token = "a1".repeat(32);
    assert_eq!(
        (ex.status, ex.body),
        (200, format!(r#"{{"token":"{token}"}}"#))
    );
    let known = status(&mut rig);
    sample("InputTokenStatus", "configured", &known);
    assert_eq!(known.body, CONFIGURED);
    let record = &rig.flash[&(RecordKey::InputToken as u8)];
    assert!(!record.windows(4).any(|bytes| bytes == [A; 4]));

    // Its bytes in the order drawn, and the digest of these, not of their hex.
    assert!(accepts(&rig, &header(A)));
    assert!(accepts(&reboot(&rig), &header(A)));
}

#[test]
fn scenario_stolen_session() {
    let mut rig = rig();
    issue(&mut rig, A);
    for _ in 0..5 {
        let ex = change_with(&mut rig, &body("issue", "000000"), Some(B), true, |_| ());
        assert_error(&ex, 401, "wrong_pin");
        assert!(accepts(&rig, &header(A)) && !accepts(&rig, &header(B)));
    }
    // The lockout is the one of every PIN check, and holds with the right PIN too.
    for action in ["issue", "revoke"] {
        let ex = change(&mut rig, action, B);
        sample("InputToken", "locked_out", &ex);
        assert_eq!((ex.status, ex.retry_after_s), (429, Some(30)));
    }
    assert!(accepts(&rig, &header(A)));
}

/// The report itself is group 3; the check it makes after its body sees the token of that moment.
#[test]
fn scenario_no_stale_authorization() {
    let mut rig = rig();
    issue(&mut rig, A);
    let session = rig.authorization();
    let replace = body("issue", PIN);
    stage(&mut rig, &replace, Some(&session), Some(B), |_| ()).expect("staged");
    // Until the store ends, the old token and no other.
    assert!(accepts(&rig, &header(A)) && !accepts(&rig, &header(B)));
    rig.flash_all(true);
    for rig in [&rig, &reboot(&rig)] {
        assert!(accepts(rig, &header(B)) && !accepts(rig, &header(A)));
    }
}

#[test]
fn a_revoked_token_is_refused_at_once_and_after_a_restart() {
    let mut rig = rig();
    issue(&mut rig, A);
    let session = rig.authorization();
    let revoke = body("revoke", PIN);
    let answer = stage(&mut rig, &revoke, Some(&session), None, |_| ()).expect("staged");
    assert!(!accepts(&rig, &header(A)), "before it is stored");
    rig.flash_all(true);
    assert_eq!(rig.token_results, [Ok(())]);
    assert_eq!((answer.status, answer.body.as_str()), (200, NOT_CONFIGURED));
    assert_eq!(status(&mut rig).body, NOT_CONFIGURED);
    assert!(!accepts(&reboot(&rig), &header(A)));
    // Again, with nothing left to erase.
    let ex = change(&mut rig, "revoke", 0);
    sample("InputTokenStatus", "revoked", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (200, NOT_CONFIGURED));
}

#[test]
fn scenario_lost_issue_response() {
    let mut rig = rig();
    let session = rig.authorization();
    let request = body("issue", PIN);
    // The client is gone once the change is staged: its answer is dropped, the store goes on.
    drop(stage(&mut rig, &request, Some(&session), Some(A), |_| ()).expect("staged"));
    rig.flash_all(true);
    let mut rig = reboot(&rig);
    assert_eq!(status(&mut rig).body, CONFIGURED);
    issue(&mut rig, B);
    assert!(!accepts(&rig, &header(A)));
}

#[test]
fn scenario_no_privilege_escalation() {
    let mut rig = rig();
    issue(&mut rig, A);
    let token = header(A);
    let now = rig.now();
    let refused = rig.auth.authorize(Access::SESSION, Some(&token), now);
    assert_eq!(refused.expect_err("no session"), ApiError::Unauthorized);
    let another = stage(&mut rig, &body("issue", PIN), Some(&token), Some(B), |_| ());
    assert_eq!(another.expect_err("no session"), ApiError::Unauthorized);
    let command = rapi::InstallerCommand::SetCableDetection(true);
    let refused = rig.auth.grant(command, Some(&token), now);
    assert_eq!(refused.expect_err("no session"), ApiError::Unauthorized);
}

/// I1: what is not the token in force is refused, open pages and a live session included, and changes
/// neither the session nor the lockout.
#[test]
fn only_the_token_in_force_authorizes_a_report() {
    let mut rig = rig();
    let session = rig.authorization();
    assert!(!accepts(&rig, &session), "no token yet");
    issue(&mut rig, A);
    let hex = "a1".repeat(32);
    let refused = [
        String::new(), // Two headers: what `http.rs` gives then.
        "Bearer ".into(),
        hex.clone(),
        format!("Basic {hex}"),
        format!("Bearer  {hex}"),
        format!("Bearer {hex} "),
        format!("Bearer {}", hex.to_uppercase()),
        format!("Bearer {}", &hex[1..]),
        format!("Bearer {hex}a"),
        format!("Bearer {}", "g1".repeat(32)),
        format!("Bearer {}", "0".repeat(64)),
    ];
    let open = rig.with_every_page_open();
    for rig in [&rig, &open] {
        assert!(authorize(&rig.config, &ShownToken::new(None)).is_err());
        assert!(!accepts(rig, &session));
        for header in &refused {
            assert!(!accepts(rig, header.as_bytes()), "{header:?}");
        }
        // The scheme has no case.
        assert!(accepts(rig, format!("bEARER {hex}").as_bytes()));
    }
}

#[test]
fn a_unit_without_a_known_password_accepts_no_report() {
    let mut claimed = rig();
    issue(&mut claimed, A);
    let mut flash = claimed.flash.clone();
    flash.remove(&(RecordKey::Credentials as u8));
    // Lost credentials, then a unit that never had any.
    let lost = Rig::boot(flash.clone());
    flash.retain(|key, _| *key == RecordKey::InputToken as u8);
    for rig in [&lost, &Rig::boot(flash)] {
        assert!(!accepts(rig, &header(A)));
    }
}

/// `api-auth`: "Three pages always ask for the password".
#[test]
fn scenario_every_other_page_open() {
    let mut rig = rig().with_open_pages(Pages::ALL);
    rig.config.image_confirmed();
    let ex = status(&mut rig);
    sample("InputTokenStatus", "no_session", &ex);
    assert_error(&ex, 401, "unauthorized");
    for header in [None, Some(&b"Bearer 0123456789abcdef0123456789abcdef"[..])] {
        let staged = stage(&mut rig, &body("issue", PIN), header, Some(A), |_| ());
        assert_eq!(staged.expect_err("refused"), ApiError::Unauthorized);
    }
    assert!(!rig.flash(true), "nothing staged");
}

/// What may change while the PIN is hashed is checked again, with nothing staged.
#[test]
fn a_change_is_refused_when_the_unit_changed_during_the_pin_check() {
    fn log_out(rig: &mut Rig) {
        let (session, now) = (rig.authorization(), rig.now());
        rig.auth.logout(Some(&session), now).expect("logged in");
    }
    fn latch(rig: &mut Rig) {
        let off = Command::SetMode(Mode::Off);
        std::mem::forget(rig.slots.submit_exclusive(off, rig.now()).expect("latched"));
    }
    fn reset(rig: &mut Rig) {
        rig.config.factory_reset(rig.now());
    }
    fn another_change(rig: &mut Rig) {
        rig.config.stage_input_token_revocation().expect("allowed");
        rig.config.stage_input_token_revocation().expect_err("busy");
    }
    type Meanwhile = fn(&mut Rig);
    // The last: whether the token of before still works. The other change is a revocation.
    let cases: [(Meanwhile, u16, &str, bool); 4] = [
        (log_out, 401, "unauthorized", true),
        (latch, 503, "busy", true),
        (reset, 503, "busy", true),
        (another_change, 503, "busy", false),
    ];
    for (meanwhile, status, code, works) in cases {
        for action in ["issue", "revoke"] {
            let mut rig = rig();
            issue(&mut rig, A);
            let request = body(action, PIN);
            let ex = change_with(&mut rig, &request, Some(B), true, meanwhile);
            assert_error(&ex, status, code);
            assert!(!accepts(&rig, &header(B)));
            assert_eq!(accepts(&rig, &header(A)), works, "{action} {code}");
        }
    }
}

/// Refused before the PIN: nothing is counted, and the slot of the lockout is free again.
#[test]
fn a_refusal_before_the_pin_check_counts_nothing() {
    let mut unconfirmed = Rig::bare(Some(32_000), None);
    for action in ["issue", "revoke"] {
        for _ in 0..6 {
            let request = body(action, "000000");
            let ex = change_with(&mut unconfirmed, &request, Some(A), true, |_| ());
            sample("InputToken", "image_not_confirmed", &ex);
            assert_error(&ex, 409, "image_not_confirmed");
        }
    }
    unconfirmed.config.image_confirmed();
    issue(&mut unconfirmed, A);

    let mut rig = unconfirmed;
    for request in [
        "{}".to_owned(),
        r#"{"action":"issue"}"#.to_owned(),
        body("rotate", "000000"),
        body("", "000000"),
        r#"{"action":0,"current_pin":"000000"}"#.to_owned(),
        body("issue", "000000").replace('{', r#"{"ttl":1,"#),
    ] {
        let ex = change_with(&mut rig, &request, Some(B), true, |_| ());
        assert_error(&ex, 400, "invalid_body");
    }
    // No entropy: no new token, but the one there is can be revoked.
    for _ in 0..6 {
        let ex = change_with(&mut rig, &body("issue", "000000"), None, true, |_| ());
        assert_error(&ex, 503, "busy");
    }
    assert!(accepts(&rig, &header(A)));
    let ex = change_with(&mut rig, &body("revoke", PIN), None, true, |_| ());
    assert_eq!(ex.status, 200);
}

/// A factory reset that holds the command path refuses before the PIN is hashed, counts nothing and
/// leaves the slot of the lockout free.
#[test]
fn a_reset_that_pauses_the_charger_refuses_before_the_pin() {
    let mut rig = rig();
    issue(&mut rig, A);
    let (exclusive, pending, _queued) = (rig.slots)
        .submit_exclusive(Command::SetMode(Mode::Off), rig.now())
        .expect("latched");
    let session = rig.authorization();
    for action in ["issue", "revoke"] {
        for _ in 0..6 {
            let hashed = |_: &mut Rig| panic!("the PIN was hashed");
            let wrong = body(action, "000000");
            let staged = stage(&mut rig, &wrong, Some(&session), Some(B), hashed);
            assert_eq!(staged.expect_err("refused"), ApiError::Busy);
        }
    }
    drop((exclusive, pending));
    issue(&mut rig, B);
}

/// One PIN check at a time, whatever the route: the second is refused without a hash.
#[test]
fn a_change_waits_for_another_pin_check_or_write() {
    let mut rig = rig();
    issue(&mut rig, A);
    let session = rig.authorization();
    let refused = |rig: &mut Rig| {
        let hashed = |_: &mut Rig| panic!("the PIN was hashed");
        let staged = stage(rig, &body("revoke", PIN), Some(&session), None, hashed);
        let refused = ApiError::LockedOut { retry_after_s: 1 };
        assert_eq!(staged.expect_err("refused"), refused);
    };

    let login = format!(r#"{{"pin":"{PIN}"}}"#);
    let req = request("POST", "/api/v1/auth/login", &login);
    let Ok(Call::Login(gated)) = dispatch(&POLICY, &req) else {
        panic!("not the login route")
    };
    let now = rig.now();
    let login = rig.auth.begin_login(gated, now).expect("admitted");
    refused(&mut rig);
    let ended = rig.auth.step_login(login, u32::MAX, now, || [8; 16]);
    ended.expect("a session");

    let access = format!(r#"{{"open_pages":[],"current_pin":"{PIN}"}}"#);
    let req = request("PUT", "/api/v1/installer/access", &access);
    let Ok(Call::SetAccess(gated)) = dispatch(&POLICY, &req) else {
        panic!("not the access route")
    };
    let accepted = rig.auth.set_access(gated, Some(&session), now);
    accepted.expect("accepted");
    refused(&mut rig); // its PIN is being checked
    while !matches!(rig.auth.poll_pin(now, u32::MAX), PinPoll::Stage(_)) {}
    refused(&mut rig); // its record is being stored
    assert!(accepts(&rig, &header(A)));
}

/// A hash slower than the lease of the lockout: it still counts while nothing took its place, and is
/// worth nothing once something did.
#[test]
fn a_pin_check_past_its_lease() {
    let mut rig = rig();
    let late = |rig: &mut Rig| rig.h.now += LEASE_MS + 1;
    let ex = change_with(&mut rig, &body("issue", PIN), Some(A), true, late);
    assert_eq!(ex.status, 200);

    let taken_over = |rig: &mut Rig| {
        late(rig);
        issue(rig, B);
    };
    let ex = change_with(&mut rig, &body("revoke", PIN), None, true, taken_over);
    assert_error(&ex, 401, "wrong_pin");
    assert!(accepts(&rig, &header(B)));
}

/// Both ways a store fails, and the completion that comes with no operation.
#[test]
fn a_change_that_is_not_stored_answers_storage_error() {
    let mut rig = rig();
    issue(&mut rig, A);
    let ex = change_with(&mut rig, &body("issue", PIN), Some(B), false, |_| ());
    sample("InputToken", "storage_error", &ex);
    assert_error(&ex, 503, "storage_error");
    assert!(accepts(&rig, &header(A)) && !accepts(&rig, &header(B)));

    // Forgotten in RAM, still in flash: the status says so.
    let ex = change_with(&mut rig, &body("revoke", PIN), None, false, |_| ());
    assert_error(&ex, 503, "storage_error");
    assert!(!accepts(&rig, &header(A)));
    assert_eq!(status(&mut rig).body, CONFIGURED);
    assert!(accepts(&reboot(&rig), &header(A)));

    // Done, but it could not be read back.
    let session = rig.authorization();
    stage(&mut rig, &body("revoke", PIN), Some(&session), None, |_| ()).expect("staged");
    assert!(rig.flash_start());
    let op = rig.in_flash.take().expect("the erase");
    let unread = OpResult {
        ok: true,
        turned_read_only: true,
    };
    let now = rig.now();
    let completion = rig.config.done(now, op.key(), unread).expect("its end");
    let refused = Some(Err(ApiError::StorageError));
    assert_eq!(stored_result(&completion), refused);

    // A factory reset takes the place of a change that waits: reported without an operation.
    for action in ["issue", "revoke"] {
        let mut rig = reboot(&rig);
        let (session, request) = (rig.authorization(), body(action, PIN));
        stage(&mut rig, &request, Some(&session), Some(B), |_| ()).expect("staged");
        rig.config.factory_reset(rig.now());
        assert!(rig.flash_start() && rig.in_flash.is_none(), "a report");
        assert_eq!(rig.token_results, [Err(ApiError::StorageError)]);
    }
}

#[test]
fn a_restart_waits_for_the_end_of_a_change() {
    let mut rig = rig();
    issue(&mut rig, A);
    assert!(!restart_waits_for_input_token(&rig.config));
    let session = rig.authorization();
    stage(&mut rig, &body("revoke", PIN), Some(&session), None, |_| ()).expect("staged");
    assert!(restart_waits_for_input_token(&rig.config), "queued");
    assert!(rig.flash_start());
    assert!(restart_waits_for_input_token(&rig.config), "in flight");
    assert!(rig.flash_end(true));
    assert!(!restart_waits_for_input_token(&rig.config));
    // Not before the image mark either: nothing can be queued then.
    assert!(!restart_waits_for_input_token(
        &Rig::bare(None, None).config
    ));
}

#[test]
fn the_requests_and_the_refusals_match_the_contract() {
    for action in ["issue", "revoke"] {
        let ex = Exchange {
            status: 200,
            retry_after_s: None,
            body: body(action, PIN),
        };
        write("InputTokenRequest", action, &ex);
    }
    let mut unclaimed = Rig::boot(Default::default());
    let staged = stage(&mut unclaimed, &body("issue", PIN), None, Some(A), |_| ());
    let ex = error_exchange(staged.expect_err("refused"));
    assert_declared("POST", PATH, &ex);
    assert_error(&ex, 409, "pin_not_set");
    let mut buf = [0; ERROR_BUF];
    assert!(render_status(false, &mut buf).is_ok());
    assert!(render::error(ApiError::StorageError, &mut buf).is_ok());
}

proptest! {
    /// I1 in general: any change of the header but the case of its scheme is refused.
    #[test]
    fn a_header_changed_anywhere_is_refused(at in 0usize..71, byte: u8) {
        let mut rig = rig();
        rig.config
            .stage_input_token(config::InputVerifier { digest: DIGEST_OF_A })
            .expect("allowed");
        rig.flash_all(true);
        let good = header(A);
        let mut changed = good.clone();
        changed[at] = byte;
        let same = changed[..7].eq_ignore_ascii_case(&good[..7]) && changed[7..] == good[7..];
        prop_assert_eq!(accepts(&rig, &changed), same);
    }

    /// One bit of the stored digest is enough to refuse.
    #[test]
    fn a_digest_changed_anywhere_is_refused(bit in 0usize..256) {
        let mut rig = rig();
        let mut digest = DIGEST_OF_A;
        digest[bit / 8] ^= 1 << (bit % 8);
        rig.config
            .stage_input_token(config::InputVerifier { digest })
            .expect("allowed");
        rig.flash_all(true);
        prop_assert!(!accepts(&rig, &header(A)));
    }
}
