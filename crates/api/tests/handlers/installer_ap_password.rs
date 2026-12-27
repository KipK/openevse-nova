//! Task 5.11 of `m1-firmware-integration`: `PUT installer/ap-password` (design D8, owner Q1), L1,
//! through the [`Rig`] of `installer`: access control before the body, the WPA2 rule, the answer
//! only from the write's verdict, the warning from the record read at boot. Test passwords only.
use api::auth::Access;
use api::error::ApiError;
use api::installer::{render_restart_required, stage_ap_password};
use api::route::{Call, InstallerCall};
use config::{decode_provisioning, RecordKey};
use evse_core::charger::{Command, Mode};

use crate::contract::assert_declared;
use crate::installer::Rig;
use crate::samples::{error_exchange, exchange, request, route, sample, Exchange, POLICY};

const AP_PASSWORD: &str = "/api/v1/installer/ap-password";
const RESTART: &str = r#"{"restart_required":true}"#;
const NEW_PSK: &str = "test-ap-psk-1";

fn body(psk: &str) -> String {
    format!(r#"{{"ap_psk":"{psk}"}}"#)
}

/// A claimed, commissioned unit with no `provisioning` record (the default password).
fn rig() -> Rig {
    Rig::bare(Some(32_000), None)
}

fn stored_psk(rig: &Rig) -> Option<Vec<u8>> {
    let bytes = rig.flash.get(&(RecordKey::Provisioning as u8))?;
    let record = decode_provisioning(bytes).expect("a readable provisioning record");
    Some(record.ap_psk.expose().to_vec())
}

/// Router, session and staging as the glue runs them, up to the wait for the verdict.
fn stage(rig: &mut Rig, body: &str) -> Result<(), ApiError> {
    rig.installer_call("PUT", AP_PASSWORD, body, |rig, call, authorized| {
        let Call::Installer(InstallerCall::PutApPassword(gated), _) = call else {
            panic!("not the AP password PUT")
        };
        let psk = gated.open(authorized)?;
        // As the glue must: a result left by an abandoned PUT is not this one's.
        rig.ap_password_results.clear();
        stage_ap_password(&mut rig.config, rig.slots, psk)
    })
}

fn answer(result: Result<(), ApiError>) -> Exchange {
    let ex = exchange(|b| render_restart_required(result, b));
    assert_declared("PUT", AP_PASSWORD, &ex);
    ex
}

/// The whole PUT: staged, the flash writer run with `flash_ok`, the verdict rendered.
fn put(rig: &mut Rig, body: &str, flash_ok: bool) -> Exchange {
    let result = stage(rig, body).and_then(|()| {
        rig.flash_all(flash_ok);
        rig.ap_password_results.pop().expect("one verdict")
    });
    answer(result)
}

#[test]
fn scenario_custom_ap_password_is_stored_before_the_answer() {
    let mut rig = rig();
    assert!(rig.config.warnings().ap_password_default);
    stage(&mut rig, &body(NEW_PSK)).expect("staged");
    // The handler answers from the verdict alone: none before the write has ended.
    assert!(rig.flash_start(), "the write starts");
    assert!(
        rig.ap_password_results.is_empty(),
        "no verdict while writing"
    );
    assert_eq!(stored_psk(&rig), None, "nothing stored yet");
    assert!(rig.flash_end(true));
    assert_eq!(stored_psk(&rig).as_deref(), Some(NEW_PSK.as_bytes()));
    let result = rig.ap_password_results.pop().expect("the verdict");
    let ex = answer(result);
    sample("RestartRequired", "ap_password_stored", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (200, RESTART));
    assert!(!ex.body.contains(NEW_PSK));
    // Applied at the next restart: the running AP keeps the default until then.
    assert!(rig.config.warnings().ap_password_default);
    let rebooted = Rig::boot(rig.flash.clone());
    assert!(!rebooted.config.warnings().ap_password_default);
    assert_eq!(
        rebooted.config.ap_password_in_force().expose(),
        NEW_PSK.as_bytes()
    );
}

#[test]
fn a_stored_password_is_replaced() {
    let mut rig = rig();
    assert_eq!(put(&mut rig, &body("first-test-psk"), true).body, RESTART);
    assert_eq!(put(&mut rig, &body(NEW_PSK), true).body, RESTART);
    assert_eq!(stored_psk(&rig).as_deref(), Some(NEW_PSK.as_bytes()));
}

#[test]
fn ap_password_length_and_character_rules() {
    let too_short = r#"{"error":{"code":"invalid_field","field":"ap_psk","min":8,"max":63}}"#;
    let not_printable = r#"{"error":{"code":"invalid_field","field":"ap_psk"}}"#;
    let invalid_body = r#"{"error":{"code":"invalid_body"}}"#;
    let cases: [(String, u16, &str); 8] = [
        (body(&"a".repeat(7)), 422, too_short),
        (body(""), 422, too_short),
        (body(&"a".repeat(64)), 400, invalid_body),
        // A tab (escaped, so it reaches the rule) and DEL are not printable ASCII.
        (body(r"test\tpsk"), 422, not_printable),
        (body("test\u{7f}psk"), 422, not_printable),
        // Eight bytes, but not ASCII.
        (body("testpsk\u{e9}"), 422, not_printable),
        // A raw control character is not JSON.
        (body("test\npsk"), 400, invalid_body),
        (
            r#"{"ap_psk":"test-psk","extra":1}"#.to_owned(),
            400,
            invalid_body,
        ),
    ];
    let mut rig = rig();
    for (i, (body, status, expected)) in cases.iter().enumerate() {
        let ex = put(&mut rig, body, true);
        if i == 0 {
            sample("RestartRequired", "ap_password_too_short", &ex);
        }
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (*status, *expected),
            "{body}"
        );
        assert!(!rig.flash(true), "nothing staged: {body}");
    }
    assert_eq!(stored_psk(&rig), None);
    // The bounds and every printable byte are accepted.
    let printable: String = (0x20u8..=0x7e).map(char::from).take(63).collect();
    for psk in ["a".repeat(8), "a".repeat(63), printable] {
        let escaped = psk.replace('\\', r"\\").replace('"', r#"\""#);
        let ex = put(&mut rig, &body(&escaped), true);
        assert_eq!((ex.status, ex.body.as_str()), (200, RESTART), "{psk}");
        assert_eq!(stored_psk(&rig).as_deref(), Some(psk.as_bytes()));
    }
}

#[test]
fn ap_password_needs_an_installer_session_before_its_body() {
    // No session, a wrong token, and an unclaimed unit: refused whatever the body, nothing staged.
    let mut rig = rig();
    for header in [None, Some(&b"Bearer 00000000000000000000000000000000"[..])] {
        for body in [body(NEW_PSK), body("short"), "{".to_owned()] {
            let req = api::route::Request {
                authorization: header,
                ..request("PUT", AP_PASSWORD, &body)
            };
            let Ok(Call::Installer(InstallerCall::PutApPassword(_), access)) = route(&req) else {
                panic!("not the AP password PUT")
            };
            let e = rig
                .auth
                .authorize(access, req.authorization, rig.now())
                .expect_err("refused");
            let ex = error_exchange(e);
            assert_declared("PUT", AP_PASSWORD, &ex);
            assert_eq!(ex.status, 401, "{body}");
        }
    }
    let mut unclaimed = Rig::boot(Default::default());
    let req = request("PUT", AP_PASSWORD, r#"{"ap_psk":"test-ap-psk-1"}"#);
    assert!(matches!(
        api::route::dispatch(&POLICY, &req),
        Ok(Call::Installer(InstallerCall::PutApPassword(_), _))
    ));
    let e = unclaimed
        .auth
        .authorize(Access::SESSION, None, unclaimed.now())
        .expect_err("refused");
    let ex = error_exchange(e);
    assert_declared("PUT", AP_PASSWORD, &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (409, r#"{"error":{"code":"pin_not_set"}}"#)
    );
    assert!(!rig.flash(true) && !unclaimed.flash(true), "nothing staged");
    // Only PUT exists: there is no read of the password.
    let ex = route(&request("GET", AP_PASSWORD, "")).expect_err("no GET");
    assert_eq!(ex.status, 405);
}

#[test]
fn ap_password_storage_failure_and_reset_change_nothing() {
    let mut rig = rig();
    let ex = put(&mut rig, &body(NEW_PSK), false);
    sample("RestartRequired", "ap_password_storage_error", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"storage_error"}}"#)
    );
    assert_eq!(stored_psk(&rig), None);
    // A second PUT while the first write has no verdict is busy, never queued.
    stage(&mut rig, &body(NEW_PSK)).expect("staged");
    let ex = answer(stage(&mut rig, &body("other-test-psk")));
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"busy"}}"#)
    );
    rig.flash_all(true);
    assert_eq!(stored_psk(&rig).as_deref(), Some(NEW_PSK.as_bytes()));
    // While the reset's pause holds the latch, and while it erases, nothing is staged.
    let hold = rig
        .slots
        .submit_exclusive(Command::SetMode(Mode::Off), rig.now())
        .expect("latched");
    let ex = answer(stage(&mut rig, &body("other-test-psk")));
    assert_eq!(ex.body, r#"{"error":{"code":"busy"}}"#);
    assert!(!rig.flash(true), "nothing staged");
    drop(hold);
    rig.config.factory_reset(rig.now());
    let ex = answer(stage(&mut rig, &body("other-test-psk")));
    assert_eq!(ex.body, r#"{"error":{"code":"busy"}}"#);
}

#[test]
fn no_response_or_debug_output_contains_the_ap_password() {
    let mut rig = rig();
    let mut out = Vec::new();
    let raw = body(NEW_PSK);
    out.push(format!("{:?}", request("PUT", AP_PASSWORD, &raw)));
    out.push(format!("{:?}", route(&request("PUT", AP_PASSWORD, &raw))));
    rig.installer_call("PUT", AP_PASSWORD, &raw, |_, call, authorized| {
        out.push(format!("{call:?}"));
        let Call::Installer(InstallerCall::PutApPassword(gated), _) = call else {
            panic!("not the AP password PUT")
        };
        out.push(format!("{:?}", gated.open(authorized)?));
        Ok(())
    })
    .expect("opened");
    out.push(put(&mut rig, &raw, true).body);
    out.push(format!("{:?}", rig.config));
    out.push(format!("{:?}", Rig::boot(rig.flash.clone()).config));
    assert_eq!(stored_psk(&rig).as_deref(), Some(NEW_PSK.as_bytes()));
    for o in &out {
        assert!(!o.contains(NEW_PSK), "{o}");
    }
}
