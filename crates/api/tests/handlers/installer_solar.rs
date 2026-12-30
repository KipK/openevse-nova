//! `m2-solar-divert` task 5.2: `installer/solar` (whole-document body, the shared refresh delay,
//! the refusals of the shedding resource and `solar_mode_active`), L1, through the [`Rig`] of
//! `installer`.
use api::installer::{render_put_solar, render_solar, stage_solar};
use api::route::{Call, InstallerCall};
use config::{RecordKey, SolarUpdate};
use evse_core::charger::{Mode, UserSettings};
use evse_core::solar::Settings;

use crate::charger_support::normal;
use crate::contract::assert_declared;
use crate::installer::Rig;
use crate::samples::{error_exchange, exchange, sample, Exchange};

const SOLAR: &str = "/api/v1/installer/solar";
pub const DOC: &str = r#"{"enabled":true,"reference":"grid","accepted_grid_power_w":0,"hold_s":300,"battery":"none","refresh_delay_s":90}"#;

/// Commissioned on a confirmed image, so a PUT is accepted.
pub fn rig() -> Rig {
    let mut rig = Rig::bare(Some(32_000), None);
    rig.config.image_confirmed();
    rig
}

fn get(rig: &mut Rig) -> Exchange {
    let ex = rig
        .installer_call("GET", SOLAR, "", |rig, call, authorized| {
            let Call::Installer(InstallerCall::GetSolar(gated), _) = call else {
                panic!("not the solar GET")
            };
            gated.open(authorized)?;
            let (solar, delay_s) = (rig.config.solar(), rig.config.shedding().refresh_delay_s);
            Ok(exchange(|b| render_solar(&solar, delay_s, b)))
        })
        .unwrap_or_else(error_exchange);
    assert_declared("GET", SOLAR, &ex);
    ex
}

/// `PUT installer/solar` as the glue runs it: router, session, stage, flash writer, verdict,
/// then the settings in force.
pub fn put(rig: &mut Rig, body: &str, flash_ok: bool) -> Exchange {
    let staged = rig.installer_call("PUT", SOLAR, body, |rig, call, authorized| {
        let Call::Installer(InstallerCall::PutSolar(gated), _) = call else {
            panic!("not the solar PUT")
        };
        let update: SolarUpdate = gated.open(authorized)?;
        rig.solar_results.clear();
        stage_solar(&mut rig.config, rig.slots, update)
    });
    let result = staged.and_then(|()| {
        rig.flash_all(flash_ok);
        rig.solar_results.pop().expect("one verdict")
    });
    let (solar, delay_s) = (rig.config.solar(), rig.config.shedding().refresh_delay_s);
    let ex = exchange(|b| render_put_solar(result, &solar, delay_s, b));
    assert_declared("PUT", SOLAR, &ex);
    ex
}

/// The PUT is refused with `status` and `body`, and neither flash nor the settings change.
fn refused(rig: &mut Rig, request: &str, status: u16, body: &str) -> Exchange {
    let flash = rig.flash.get(&(RecordKey::Installer as u8)).cloned();
    let settings = (rig.config.solar(), rig.config.shedding());
    let ex = put(rig, request, true);
    assert_eq!((ex.status, ex.body.as_str()), (status, body));
    rig.flash_all(true);
    assert_eq!(rig.flash.get(&(RecordKey::Installer as u8)).cloned(), flash);
    assert_eq!((rig.config.solar(), rig.config.shedding()), settings);
    ex
}

#[test]
fn scenario_store_and_read_back() {
    let mut rig = rig();
    let ex = get(&mut rig);
    sample("InstallerSolar", "never_set", &ex);
    assert_eq!(ex.body, DOC.replace("true", "false"));
    let ex = put(&mut rig, DOC, true);
    sample("InstallerSolar", "stored", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (200, DOC));
    assert_eq!(get(&mut rig).body, DOC);
    // Stored: a restart reads it back.
    let mut rig = Rig::boot(rig.flash);
    assert_eq!(get(&mut rig).body, DOC);
    // Every other value of the two choices, and a shared delay that load shedding reads.
    rig.config.image_confirmed();
    for (battery, delay_s) in [("battery_first", 120), ("car_first", 45)] {
        let other = format!(
            r#"{{"enabled":true,"reference":"solar_power","accepted_grid_power_w":5000,"hold_s":0,"battery":"{battery}","refresh_delay_s":{delay_s}}}"#
        );
        assert_eq!(put(&mut rig, &other, true).body, other);
        assert_eq!(get(&mut rig).body, other);
        assert_eq!(rig.config.shedding().refresh_delay_s, delay_s);
    }
}

#[test]
fn scenario_turned_off_in_mode_solar() {
    let mut rig = rig();
    assert_eq!(put(&mut rig, DOC, true).status, 200);
    let solar = UserSettings {
        mode: Mode::Solar,
        ..normal(32_000)
    };
    let now_ms = rig.now();
    rig.config.observe_user(now_ms, &solar, None, false);
    rig.flash_all(true);
    let off = DOC.replace("true", "false");
    let ex = refused(
        &mut rig,
        &off,
        409,
        r#"{"error":{"code":"solar_mode_active"}}"#,
    );
    sample("InstallerSolar", "solar_mode_active", &ex);
    // Other settings are stored in mode Solar, and the option goes off in mode Normal.
    assert_eq!(put(&mut rig, &DOC.replace("300", "600"), true).status, 200);
    rig.config
        .observe_user(now_ms, &normal(32_000), None, false);
    rig.flash_all(true);
    assert_eq!(put(&mut rig, &off, true).body, off);
}

#[test]
fn scenario_invalid_value() {
    let mut rig = rig();
    let body = DOC.replace(
        r#""accepted_grid_power_w":0"#,
        r#""accepted_grid_power_w":6000"#,
    );
    let ex = refused(
        &mut rig,
        &body,
        422,
        r#"{"error":{"code":"invalid_field","field":"accepted_grid_power_w","min":0,"max":5000}}"#,
    );
    sample("InstallerSolar", "accepted_power_too_high", &ex);
    for (from, to, field) in [
        (r#""grid""#, r#""sun""#, "reference"),
        (r#""none""#, r#""both""#, "battery"),
    ] {
        let want = format!(r#"{{"error":{{"code":"invalid_field","field":"{field}"}}}}"#);
        refused(&mut rig, &DOC.replace(from, to), 422, &want);
    }
    let invalid = r#"{"error":{"code":"invalid_body"}}"#;
    refused(&mut rig, &DOC.replace(r#""hold_s":300,"#, ""), 400, invalid);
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
    sample("InstallerSolar", "image_not_confirmed", &ex);
    let mut rig = Rig::bare(None, None);
    rig.config.image_confirmed();
    refused(&mut rig, DOC, 409, r#"{"error":{"code":"limits_not_set"}}"#);
}

#[test]
fn a_solar_put_needs_a_session_one_writer_and_a_working_flash() {
    let mut rig = rig();
    for (method, body) in [("GET", ""), ("PUT", DOC)] {
        let req = crate::samples::request(method, SOLAR, body);
        let call = crate::samples::route(&req).expect("routed");
        let Call::Installer(_, access) = call else {
            panic!("not an installer route")
        };
        let e = rig
            .auth
            .authorize(access, None, rig.now())
            .expect_err("refused");
        assert_declared(method, SOLAR, &error_exchange(e));
    }
    let ex = put(&mut rig, DOC, false);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"storage_error"}}"#)
    );
    assert_eq!(rig.config.solar(), Settings::DEFAULT);

    let update = SolarUpdate {
        settings: Settings::DEFAULT,
        refresh_delay_s: 90,
    };
    let busy = Err(api::error::ApiError::Busy);
    assert_eq!(stage_solar(&mut rig.config, rig.slots, update), Ok(()));
    assert_eq!(stage_solar(&mut rig.config, rig.slots, update), busy);
    rig.flash_all(true);
    rig.config.factory_reset(rig.h.now);
    assert_eq!(stage_solar(&mut rig.config, rig.slots, update), busy);
}
