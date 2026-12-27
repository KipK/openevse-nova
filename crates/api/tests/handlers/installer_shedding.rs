//! `m2-load-shedding` task 4.2: `installer/shedding` (whole-document body, the image mark, the
//! commissioning precondition, one write at a time), L1, through the [`Rig`] of `installer`.
use api::error::ApiError;
use api::installer::{render_put_shedding, render_shedding, stage_shedding};
use api::route::{Call, InstallerCall};
use config::{Pages, RecordKey};
use evse_core::shedding::Settings;

use crate::contract::assert_declared;
use crate::installer::{unreadable_unit, Rig};
use crate::samples::{error_exchange, exchange, sample, Exchange};

const SHEDDING: &str = "/api/v1/installer/shedding";
const DOC: &str = r#"{"enabled":true,"power_limit_w":9000,"current_limit_ma":null,"refresh_delay_s":60,"fallback":"stop","rise_filter_s":60}"#;

/// Commissioned on a confirmed image, so a PUT is accepted.
fn rig() -> Rig {
    let mut rig = Rig::bare(Some(32_000), None);
    rig.config.image_confirmed();
    rig
}

fn get(rig: &mut Rig) -> Exchange {
    let ex = rig
        .installer_call("GET", SHEDDING, "", |rig, call, authorized| {
            let Call::Installer(InstallerCall::GetShedding(gated), _) = call else {
                panic!("not the shedding GET")
            };
            gated.open(authorized)?;
            let settings = rig.config.shedding();
            Ok(exchange(|b| render_shedding(&settings, b)))
        })
        .unwrap_or_else(error_exchange);
    assert_declared("GET", SHEDDING, &ex);
    ex
}

/// `PUT installer/shedding` as the glue runs it: router, session, stage, flash writer, verdict,
/// then the settings in force.
fn put(rig: &mut Rig, body: &str, flash_ok: bool) -> Exchange {
    let staged = rig.installer_call("PUT", SHEDDING, body, |rig, call, authorized| {
        let Call::Installer(InstallerCall::PutShedding(gated), _) = call else {
            panic!("not the shedding PUT")
        };
        let settings = gated.open(authorized)?;
        rig.shedding_results.clear();
        stage_shedding(&mut rig.config, rig.slots, settings)
    });
    let result = staged.and_then(|()| {
        rig.flash_all(flash_ok);
        rig.shedding_results.pop().expect("one verdict")
    });
    let settings = rig.config.shedding();
    let ex = exchange(|b| render_put_shedding(result, &settings, b));
    assert_declared("PUT", SHEDDING, &ex);
    ex
}

/// The PUT is refused with `status` and `body`, and neither flash nor the settings change.
fn refused(rig: &mut Rig, request: &str, status: u16, body: &str) -> Exchange {
    let flash = rig.flash.get(&(RecordKey::Installer as u8)).cloned();
    let settings = rig.config.shedding();
    let ex = put(rig, request, true);
    assert_eq!((ex.status, ex.body.as_str()), (status, body));
    rig.flash_all(true);
    assert_eq!(rig.flash.get(&(RecordKey::Installer as u8)).cloned(), flash);
    assert_eq!(rig.config.shedding(), settings);
    ex
}

#[test]
fn scenario_store_and_read_back() {
    let mut rig = rig();
    let ex = get(&mut rig);
    sample("InstallerShedding", "never_set", &ex);
    assert_eq!(rig.config.shedding(), Settings::DISABLED);
    let ex = put(&mut rig, DOC, true);
    sample("InstallerShedding", "stored", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (200, DOC));
    assert_eq!(get(&mut rig).body, DOC);
    // Stored: a restart reads it back.
    let mut rig = Rig::boot(rig.flash);
    assert_eq!(get(&mut rig).body, DOC);
    // The other limit and the other fallback.
    rig.config.image_confirmed();
    let other = r#"{"enabled":true,"power_limit_w":null,"current_limit_ma":25000,"refresh_delay_s":90,"fallback":"min","rise_filter_s":0}"#;
    assert_eq!(put(&mut rig, other, true).body, other);
    assert_eq!(rig.config.accepted_installer_max_ma(), 32_000);
}

#[test]
fn scenario_load_shedding_opened() {
    let mut rig = rig().with_open_pages(Pages::SHEDDING);
    rig.config.image_confirmed();
    assert!(rig.anonymous, "no token is sent");
    let ex = put(&mut rig, DOC, true);
    assert_eq!((ex.status, ex.body.as_str()), (200, DOC));
    let refused = rig.installer_call("GET", "/api/v1/installer/mqtt", "", |_, _, _| Ok(()));
    assert_eq!(refused, Err(ApiError::Unauthorized));
    // Stored: a restart reads it back.
    let mut rig = Rig::boot(rig.flash);
    assert_eq!(get(&mut rig).body, DOC);
}

#[test]
fn scenario_missing_field() {
    let mut rig = rig();
    let invalid = r#"{"error":{"code":"invalid_body"}}"#;
    // Every field is required, the nullable limits too.
    for field in [
        r#""enabled":true,"#,
        r#""power_limit_w":9000,"#,
        r#""current_limit_ma":null,"#,
        r#""refresh_delay_s":60,"#,
        r#""fallback":"stop","#,
        r#","rise_filter_s":60"#,
    ] {
        let body = DOC.replace(field, "");
        assert_ne!(body, DOC);
        refused(&mut rig, &body, 400, invalid);
    }
}

#[test]
fn scenario_invalid_value() {
    let mut rig = rig();
    let ex = refused(
        &mut rig,
        &DOC.replace(r#""refresh_delay_s":60"#, r#""refresh_delay_s":2"#),
        422,
        r#"{"error":{"code":"invalid_field","field":"refresh_delay_s","min":5,"max":600}}"#,
    );
    sample("InstallerShedding", "refresh_delay_too_short", &ex);
    let power =
        r#"{"error":{"code":"invalid_field","field":"power_limit_w","min":1000,"max":500000}}"#;
    // 0 is not "none".
    refused(&mut rig, &DOC.replace("9000", "0"), 422, power);
    // Enabled with no limit.
    refused(&mut rig, &DOC.replace("9000", "null"), 422, power);
    refused(
        &mut rig,
        &DOC.replace("stop", "max"),
        422,
        r#"{"error":{"code":"invalid_field","field":"fallback"}}"#,
    );
}

#[test]
fn scenario_before_the_image_mark() {
    let mut rig = Rig::bare(Some(32_000), None);
    let ex = refused(
        &mut rig,
        DOC,
        409,
        r#"{"error":{"code":"image_not_confirmed"}}"#,
    );
    sample("InstallerShedding", "image_not_confirmed", &ex);
    // It comes before `limits_not_set`.
    let mut rig = Rig::bare(None, None);
    refused(
        &mut rig,
        DOC,
        409,
        r#"{"error":{"code":"image_not_confirmed"}}"#,
    );
}

const LIMITS_NOT_SET: &str = r#"{"error":{"code":"limits_not_set"}}"#;

#[test]
fn scenario_no_installer_limits_yet() {
    let mut rig = Rig::bare(None, None);
    rig.config.image_confirmed();
    let ex = refused(&mut rig, DOC, 409, LIMITS_NOT_SET);
    sample("InstallerShedding", "limits_not_set", &ex);
}

#[test]
fn scenario_no_chosen_phase_count_yet() {
    let mut rig = unreadable_unit();
    rig.config.image_confirmed();
    assert!(rig.config.installer_phases_defaulted());
    refused(&mut rig, DOC, 409, LIMITS_NOT_SET);
}

#[test]
fn scenario_no_installer_session() {
    let mut rig = rig();
    for (method, body) in [("GET", ""), ("PUT", DOC)] {
        let req = crate::samples::request(method, SHEDDING, body);
        let call = crate::samples::route(&req).expect("routed");
        let Call::Installer(_, access) = call else {
            panic!("not an installer route")
        };
        for header in [None, Some(&b"Bearer nope"[..])] {
            let e = rig
                .auth
                .authorize(access, header, rig.now())
                .expect_err("refused");
            let ex = error_exchange(e);
            assert_declared(method, SHEDDING, &ex);
            assert_eq!(ex.status, 401);
        }
    }
}

#[test]
fn a_failed_write_changes_nothing() {
    let mut rig = rig();
    let flash = rig.flash.clone();
    let ex = put(&mut rig, DOC, false);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"storage_error"}}"#)
    );
    assert_eq!(rig.flash, flash);
    assert_eq!(rig.config.shedding(), Settings::DISABLED);
}

#[test]
fn one_write_at_a_time_and_none_during_a_reset() {
    let busy = Err(api::error::ApiError::Busy);
    let settings = Settings {
        enabled: true,
        power_limit_w: 9_000,
        ..Settings::DISABLED
    };
    let mut rig = rig();
    assert_eq!(stage_shedding(&mut rig.config, rig.slots, settings), Ok(()));
    assert_eq!(stage_shedding(&mut rig.config, rig.slots, settings), busy);
    rig.flash_all(true);
    assert_eq!(rig.shedding_results, [Ok(())]);
    rig.config.factory_reset(rig.h.now);
    assert_eq!(stage_shedding(&mut rig.config, rig.slots, settings), busy);
}
