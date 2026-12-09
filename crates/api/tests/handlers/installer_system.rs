//! Task 4.5: `installer/system` (one record, keep/clear/set secret, extra host names validated
//! by `config`, GET with the live DHCP domain), L1, through the [`Rig`] of `installer`.
use api::guard::{accept_dhcp_domain, HostPolicy};
use api::installer::{render_put_system, render_system, stage_system};
use api::route::Call;
use config::{decode_system, validate_system, RecordKey, SystemConfig, SystemInput};
use evse_core::charger::{Command, Mode};

use crate::contract::assert_declared;
use crate::installer::Rig;
use crate::samples::{error_exchange, exchange, sample, Exchange, POLICY};

const SYSTEM: &str = "/api/v1/installer/system";
const PSK: &str = "hunter2hunter2";

fn stored_system() -> SystemConfig {
    validate_system(&SystemInput {
        nominal_voltage_mv: 230_000,
        hostname: "nova-garage",
        wifi_ssid: "home",
        wifi_psk: PSK,
        sntp_server: "pool.ntp.org",
        extra_host_names: &["evse.lan"],
    })
    .expect("a valid system record")
}

fn rig() -> Rig {
    Rig::bare(Some(32_000), Some(&stored_system()))
}

fn stored(rig: &Rig) -> SystemConfig {
    decode_system(&rig.flash[&(RecordKey::System as u8)]).expect("a readable system record")
}

/// `PUT installer/system` as the glue runs it: router, session, stage, flash writer, verdict.
/// Pushes the `Debug` of the opened update to `debug`.
fn put_system(rig: &mut Rig, body: &str, flash_ok: bool, debug: &mut Vec<String>) -> Exchange {
    let staged = rig.installer_call("PUT", SYSTEM, body, |rig, call, authorized| {
        debug.push(format!("{call:?}"));
        let Call::PutInstallerSystem(gated) = call else {
            panic!("not the system PUT")
        };
        let update = gated.open(authorized)?;
        debug.push(format!("{update:?}"));
        // As the glue must: a result left by an abandoned PUT is not this one's.
        rig.system_results.clear();
        stage_system(&mut rig.config, rig.slots, update)
    });
    let result = staged.and_then(|()| {
        rig.flash_all(flash_ok);
        rig.system_results.pop().expect("one verdict")
    });
    let ex = exchange(|b| render_put_system(result, b));
    assert_declared("PUT", SYSTEM, &ex);
    ex
}

fn get_system(rig: &mut Rig, policy: &HostPolicy<'_>) -> Exchange {
    let ex = rig
        .installer_call("GET", SYSTEM, "", |rig, call, authorized| {
            let Call::GetInstallerSystem(gated) = call else {
                panic!("not the system GET")
            };
            gated.open(authorized)?;
            Ok(exchange(|b| render_system(rig.config.system(), policy, b)))
        })
        .unwrap_or_else(error_exchange);
    assert_declared("GET", SYSTEM, &ex);
    ex
}

const RESTART: &str = r#"{"restart_required":true}"#;

fn body(names: Option<&str>, psk: Option<&str>) -> String {
    let names = names.map_or(String::new(), |n| format!(r#","extra_host_names":{n}"#));
    let psk = psk.map_or(String::new(), |p| format!(r#","wifi_psk":"{p}""#));
    format!(
        r#"{{"nominal_voltage_mv":230000,"hostname":"nova-garage","wifi_ssid":"home2","sntp_server":"pool.ntp.org"{names}{psk}}}"#
    )
}

#[test]
fn scenario_wi_fi_password_kept() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let ex = put_system(&mut rig, &body(Some("[]"), None), true, &mut debug);
    sample("RestartRequired", "psk_kept", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (200, RESTART));
    let s = stored(&rig);
    assert_eq!(s.wifi_psk.expose(), PSK.as_bytes(), "the password is kept");
    assert_eq!(
        s.wifi_ssid.as_str(),
        "home2",
        "the rest is the new document"
    );
    assert!(s.extra_host_names.is_empty());
    assert!(!ex.body.contains(PSK));
}

#[test]
fn wi_fi_password_cleared_and_set() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let ex = put_system(&mut rig, &body(None, Some("")), true, &mut debug);
    assert_eq!(ex.body, RESTART);
    assert!(!stored(&rig).wifi_psk.is_set());
    let ex = put_system(&mut rig, &body(None, Some("longenough")), true, &mut debug);
    assert_eq!(ex.body, RESTART);
    assert_eq!(stored(&rig).wifi_psk.expose(), b"longenough");
}

#[test]
fn scenario_extra_host_names_stored() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let names = r#"["nova.lan","evse.example.org"]"#;
    let ex = put_system(&mut rig, &body(Some(names), None), true, &mut debug);
    sample("RestartRequired", "extra_names", &ex);
    assert_eq!(ex.body, RESTART);
    let ex = get_system(&mut rig, &POLICY);
    sample("InstallerSystem", "extra_names", &ex);
    assert_eq!(
        ex.body,
        r#"{"nominal_voltage_mv":230000,"hostname":"nova-garage","extra_host_names":["nova.lan","evse.example.org"],"dhcp_domain":null,"wifi_ssid":"home2","wifi_psk_set":true,"sntp_server":"pool.ntp.org"}"#
    );
}

#[test]
fn extra_host_names_absent_are_kept() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let ex = put_system(&mut rig, &body(None, None), true, &mut debug);
    assert_eq!(ex.body, RESTART);
    let names = stored(&rig).extra_host_names;
    assert_eq!(names.len(), 1);
    assert_eq!(
        names[0].as_str(),
        "evse.lan",
        "a PUT without the field keeps them"
    );
}

#[test]
fn get_shows_the_live_dhcp_domain() {
    let mut rig = rig();
    // DHCP option 15 "lan".
    let domain = accept_dhcp_domain("nova-garage", &[15, 3, b'l', b'a', b'n', 255]).expect("lan");
    let policy = HostPolicy {
        dhcp_domain: Some(&domain),
        ..POLICY
    };
    let ex = get_system(&mut rig, &policy);
    sample("InstallerSystem", "dhcp_domain", &ex);
    assert!(ex.body.contains(r#""dhcp_domain":"lan""#), "{}", ex.body);
    assert!(ex.body.contains(r#""extra_host_names":["evse.lan"]"#));
}

#[test]
fn scenario_loopback_extra_host_name() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let ex = put_system(
        &mut rig,
        &body(Some(r#"["localhost"]"#), None),
        true,
        &mut debug,
    );
    sample("InstallerSystem", "loopback_extra_name", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (
            422,
            r#"{"error":{"code":"invalid_field","field":"extra_host_names","min":1,"max":64}}"#
        )
    );
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), stored_system());
}

#[test]
fn scenario_too_many_extra_host_names() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let five = r#"["a.lan","b.lan","c.lan","d.lan","e.lan"]"#;
    let ex = put_system(&mut rig, &body(Some(five), None), true, &mut debug);
    sample("InstallerSystem", "too_many_extra_names", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (400, r#"{"error":{"code":"invalid_body"}}"#)
    );
    // A name over 64 bytes and an explicit null are 400 too.
    let long = format!(r#"["{}.lan"]"#, "a".repeat(61));
    for names in [long.as_str(), "null"] {
        let ex = put_system(&mut rig, &body(Some(names), None), true, &mut debug);
        assert_eq!(ex.status, 400, "{names}");
    }
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), stored_system());
}

#[test]
fn system_storage_failure_changes_nothing() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let ex = put_system(&mut rig, &body(Some("[]"), None), false, &mut debug);
    sample("RestartRequired", "storage_error", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"storage_error"}}"#)
    );
    assert_eq!(stored(&rig), stored_system());
    // While the reset's pause holds the latch, and while it erases, nothing is staged.
    let hold = rig
        .slots
        .submit_exclusive(Command::SetMode(Mode::Off), rig.now())
        .expect("latched");
    let ex = put_system(&mut rig, &body(Some("[]"), None), true, &mut debug);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"busy"}}"#)
    );
    assert!(!rig.flash(true), "nothing staged");
    drop(hold);
    rig.config.factory_reset(rig.now());
    let ex = put_system(&mut rig, &body(Some("[]"), None), true, &mut debug);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"busy"}}"#)
    );
}

#[test]
fn no_response_or_debug_output_contains_a_stored_secret() {
    let mut rig = rig();
    let mut out = Vec::new();
    let new_psk = "s3cr3t-passphrase";
    let responses = [
        get_system(&mut rig, &POLICY),
        put_system(&mut rig, &body(None, None), true, &mut out),
        put_system(&mut rig, &body(None, Some(new_psk)), true, &mut out),
        get_system(&mut rig, &POLICY),
        rig.get_limits(),
    ];
    assert_eq!(stored(&rig).wifi_psk.expose(), new_psk.as_bytes());
    out.extend(responses.iter().map(|ex| ex.body.clone()));
    out.push(format!("{:?}", rig.config));
    out.push(format!("{:?}", rig.config.system()));
    out.push(format!("{:?}", rig.applier));
    out.push(format!("{:?}", rig.channel));
    assert!(out.iter().any(|o| o.contains("wifi_psk")));
    for o in &out {
        assert!(!o.contains(PSK) && !o.contains(new_psk), "{o}");
    }
}
