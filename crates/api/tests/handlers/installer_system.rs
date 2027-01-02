//! Task 4.5 and `m1-setup-network` 1.7: `installer/system`, `installer/voltage` and
//! `installer/host-names` (parts of one record, the stored Wi-Fi network kept, extra host names
//! validated by `config`), L1, through the [`Rig`] of `installer`.
use api::installer::{
    render_display_text, render_host_names, render_led, render_restart_required, render_system,
    render_voltage, render_wake, stage_system,
};
use api::route::{Call, InstallerCall};
use config::{decode_system, validate_system, RecordKey, SystemConfig, SystemInput};
use evse_core::charger::{Command, Mode};
use evse_core::screen::DisplayText;

use crate::contract::assert_declared;
use crate::installer::Rig;
use crate::samples::{error_exchange, exchange, sample, Exchange};

const SYSTEM: &str = "/api/v1/installer/system";
pub const VOLTAGE: &str = "/api/v1/installer/voltage";
pub const HOST_NAMES: &str = "/api/v1/installer/host-names";
const WAKE: &str = "/api/v1/installer/wake";
const LED: &str = "/api/v1/installer/led";
const LED_BODY: &str = r#"{"brightness_pct":20,"rest_brightness_pct":5,"rest_delay_s":120}"#;
const DISPLAY_TEXT: &str = "/api/v1/installer/display-text";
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

pub fn rig() -> Rig {
    Rig::bare(Some(32_000), Some(&stored_system()))
}

fn stored(rig: &Rig) -> SystemConfig {
    decode_system(&rig.flash[&(RecordKey::System as u8)]).expect("a readable system record")
}

pub fn put_system(rig: &mut Rig, body: &str, flash_ok: bool, debug: &mut Vec<String>) -> Exchange {
    put_part(rig, SYSTEM, body, flash_ok, debug)
}

/// A `PUT` of a part of the record as the glue runs it: router, session, stage, flash writer,
/// verdict. Pushes the `Debug` of the opened update to `debug`.
pub fn put_part(
    rig: &mut Rig,
    path: &str,
    body: &str,
    flash_ok: bool,
    debug: &mut Vec<String>,
) -> Exchange {
    let staged = rig.installer_call("PUT", path, body, |rig, call, authorized| {
        debug.push(format!("{call:?}"));
        let Call::Installer(InstallerCall::PutSystem(gated), _) = call else {
            panic!("not a PUT of the system record")
        };
        let update = gated.open(authorized)?;
        debug.push(format!("{update:?}"));
        // As the glue must: a result left by an abandoned PUT is not this one's.
        rig.system_results.clear();
        stage_system(&mut rig.config, rig.slots, update)
    });
    let result = staged.and_then(|document| {
        rig.flash_all(flash_ok);
        rig.system_results.pop().expect("one verdict")?;
        Ok(document)
    });
    let ex = match result {
        Ok(Some(render)) => exchange(|b| render(rig.config.system(), b)),
        Ok(None) => exchange(|b| render_restart_required(Ok(()), b)),
        Err(e) => error_exchange(e),
    };
    assert_declared("PUT", path, &ex);
    ex
}

fn put_voltage(rig: &mut Rig, mv: u32) -> Exchange {
    let body = format!(r#"{{"nominal_voltage_mv":{mv}}}"#);
    put_part(rig, VOLTAGE, &body, true, &mut Vec::new())
}

fn put_names(rig: &mut Rig, names: &str) -> Exchange {
    let body = format!(r#"{{"extra_host_names":{names}}}"#);
    put_part(rig, HOST_NAMES, &body, true, &mut Vec::new())
}

pub fn put_led(rig: &mut Rig, body: &str, flash_ok: bool) -> Exchange {
    put_part(rig, LED, body, flash_ok, &mut Vec::new())
}

pub fn put_display_text(rig: &mut Rig, body: &str, flash_ok: bool) -> Exchange {
    put_part(rig, DISPLAY_TEXT, body, flash_ok, &mut Vec::new())
}

pub fn put_wake(rig: &mut Rig, body: &str, flash_ok: bool) -> Exchange {
    put_part(rig, WAKE, body, flash_ok, &mut Vec::new())
}

fn get_part(rig: &mut Rig, path: &str) -> Exchange {
    let ex = rig
        .installer_call("GET", path, "", |rig, call, authorized| {
            let Call::Installer(call, _) = call else {
                panic!("not an installer route")
            };
            let (gated, render): (_, fn(&SystemConfig, &mut [u8]) -> _) = match call {
                InstallerCall::GetSystem(gated) => (gated, render_system),
                InstallerCall::GetVoltage(gated) => (gated, render_voltage),
                InstallerCall::GetHostNames(gated) => (gated, render_host_names),
                InstallerCall::GetWake(gated) => (gated, render_wake),
                InstallerCall::GetLed(gated) => (gated, render_led),
                InstallerCall::GetDisplayText(gated) => (gated, render_display_text),
                other => panic!("{other:?}"),
            };
            gated.open(authorized)?;
            Ok(exchange(|b| render(rig.config.system(), b)))
        })
        .unwrap_or_else(error_exchange);
    assert_declared("GET", path, &ex);
    ex
}

fn get_system(rig: &mut Rig) -> Exchange {
    get_part(rig, SYSTEM)
}

const RESTART: &str = r#"{"restart_required":true}"#;

const BODY: &str = r#"{"hostname":"nova-attic","sntp_server":"time.lan"}"#;

/// [`stored_system`] with the names of [`BODY`].
fn renamed() -> SystemConfig {
    let mut system = stored_system();
    system.hostname = "nova-attic".try_into().expect("fits");
    system.sntp_server = "time.lan".try_into().expect("fits");
    system
}

const INVALID_BODY: &str = r#"{"error":{"code":"invalid_body"}}"#;

#[test]
fn scenario_wake_options_stored() {
    let mut rig = rig();
    let off = r#"{"wake_vehicle":false,"short_charge":false,"manual_start":false}"#;
    assert_eq!(get_part(&mut rig, WAKE).body, off);
    let body = r#"{"wake_vehicle":true,"short_charge":false,"manual_start":true}"#;
    let ex = put_wake(&mut rig, body, true);
    sample("InstallerWake", "stored", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (200, body));
    let ex = get_part(&mut rig, WAKE);
    assert_eq!((ex.status, ex.body.as_str()), (200, body));
    let mut expected = stored_system();
    expected.wake.wake_vehicle = true;
    expected.wake.manual_start = true;
    assert_eq!(stored(&rig), expected);
    assert_eq!(rig.config.system(), &expected);
}

#[test]
fn scenario_wake_options_write_failed() {
    let mut rig = rig();
    let body = r#"{"wake_vehicle":false,"short_charge":true,"manual_start":true}"#;
    let ex = put_wake(&mut rig, body, false);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"storage_error"}}"#)
    );
    assert_eq!(stored(&rig), stored_system());
    assert_eq!(rig.config.system(), &stored_system());
}

#[test]
fn wake_options_require_exactly_three_booleans() {
    let mut rig = rig();
    for body in [
        // Scenario "Field missing".
        r#"{"wake_vehicle":true,"short_charge":false}"#,
        r#"{"wake_vehicle":true,"manual_start":false}"#,
        r#"{"short_charge":false,"manual_start":false}"#,
        r#"{"wake_vehicle":1,"short_charge":true,"manual_start":false}"#,
        r#"{"wake_vehicle":true,"short_charge":null,"manual_start":false}"#,
        r#"{"wake_vehicle":true,"short_charge":false,"manual_start":"on"}"#,
        r#"{"wake_vehicle":true,"short_charge":false,"manual_start":false,"hostname":"x"}"#,
    ] {
        let ex = put_wake(&mut rig, body, true);
        assert_eq!((ex.status, ex.body.as_str()), (400, INVALID_BODY), "{body}");
    }
    assert_eq!(stored(&rig), stored_system());
}

#[test]
fn scenario_wi_fi_network_kept() {
    let mut rig = rig();
    let ex = put_system(&mut rig, BODY, true, &mut Vec::new());
    sample("RestartRequired", "network_kept", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (200, RESTART));
    // The network, the voltage and the extra names are those of before.
    assert_eq!(stored(&rig), renamed());
    assert!(!ex.body.contains(PSK));
}

#[test]
fn scenario_wi_fi_voltage_and_name_fields_refused() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let fields = [
        // On routes of their own since m3-settings-by-subject.
        r#","nominal_voltage_mv":230000"#,
        r#","extra_host_names":[]"#,
        r#","wifi_ssid":"other""#,
        r#","wifi_psk":"new-passphrase""#,
        r#","wifi_ssid":"home","wifi_psk":"""#,
        r#","wifi_ssid":"""#,
    ];
    for f in fields {
        let b = BODY.replace('}', &format!("{f}}}"));
        let ex = put_system(&mut rig, &b, true, &mut debug);
        sample("RestartRequired", "wifi_fields_refused", &ex);
        assert_eq!((ex.status, ex.body.as_str()), (400, INVALID_BODY), "{f}");
        assert!(!ex.body.contains("new-passphrase"));
    }
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), stored_system());
}

#[test]
fn scenario_extra_host_names_stored() {
    let mut rig = rig();
    let ex = put_names(&mut rig, r#"["nova.lan","evse.example.org"]"#);
    sample("RestartRequired", "extra_names", &ex);
    assert_eq!(ex.body, RESTART);
    let ex = get_part(&mut rig, HOST_NAMES);
    sample("InstallerHostNames", "extra_names", &ex);
    assert_eq!(
        ex.body,
        r#"{"extra_host_names":["nova.lan","evse.example.org"]}"#
    );
    let ex = get_system(&mut rig);
    sample("InstallerSystem", "without_the_names", &ex);
    assert_eq!(
        ex.body,
        r#"{"hostname":"nova-garage","wifi_ssid":"home","wifi_psk_set":true,"sntp_server":"pool.ntp.org"}"#
    );
    assert_eq!(put_names(&mut rig, "[]").status, 200);
    assert!(stored(&rig).extra_host_names.is_empty());
}

/// Spec `local-api` "Stored and applied" (`m4-status-led`): the document, not "restart required",
/// and the other settings of the record are kept.
#[test]
fn scenario_led_settings_stored_and_applied() {
    let mut rig = rig();
    let ex = put_led(&mut rig, LED_BODY, true);
    sample("InstallerLed", "stored", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (200, LED_BODY));
    let ex = get_part(&mut rig, LED);
    sample("InstallerLed", "read", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (200, LED_BODY));
    let led = evse_core::status_led::Settings {
        brightness_pct: 20,
        rest_brightness_pct: 5,
        rest_delay_s: 120,
    };
    let expected = SystemConfig {
        led,
        ..stored_system()
    };
    assert_eq!(stored(&rig), expected);
    assert_eq!(rig.config.system().led, led, "in force without a restart");
}

/// Spec `local-api` "Out of range".
#[test]
fn scenario_led_settings_out_of_range() {
    let mut rig = rig();
    let body = |brightness: u32, rest: u32, delay: u32| {
        format!(
            r#"{{"brightness_pct":{brightness},"rest_brightness_pct":{rest},"rest_delay_s":{delay}}}"#
        )
    };
    for (bad, field, min, max) in [
        (body(101, 0, 60), "brightness_pct", 0, 100),
        (body(296, 0, 60), "brightness_pct", 0, 100),
        (body(40, 101, 60), "rest_brightness_pct", 0, 100),
        (body(40, 0, 9), "rest_delay_s", 10, 3_600),
        (body(40, 0, 3_601), "rest_delay_s", 10, 3_600),
        (body(40, 0, 65_596), "rest_delay_s", 10, 3_600),
    ] {
        let ex = put_led(&mut rig, &bad, true);
        sample("InstallerLed", "out_of_range", &ex);
        let error = format!(
            r#"{{"error":{{"code":"invalid_field","field":"{field}","min":{min},"max":{max}}}}}"#
        );
        assert_eq!((ex.status, ex.body), (422, error), "{bad}");
    }
    for bad in [
        "{}",
        r#"{"brightness_pct":40,"rest_brightness_pct":0}"#,
        r#"{"brightness_pct":-1,"rest_brightness_pct":0,"rest_delay_s":60}"#,
        r#"{"brightness_pct":40,"rest_brightness_pct":0,"rest_delay_s":60,"hostname":"x"}"#,
    ] {
        let ex = put_led(&mut rig, bad, true);
        assert_eq!((ex.status, ex.body.as_str()), (400, INVALID_BODY), "{bad}");
    }
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), stored_system());
}

/// Spec `local-api` "Storage failure".
#[test]
fn scenario_led_settings_storage_failure() {
    let mut rig = rig();
    let ex = put_led(&mut rig, LED_BODY, false);
    sample("InstallerLed", "storage_error", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"storage_error"}}"#)
    );
    assert_eq!(rig.config.system(), &stored_system());
    assert_eq!(stored(&rig), stored_system());
}

/// Spec `local-api` "Stored and applied" (`m4-controller-display`).
#[test]
fn scenario_display_text_stored_and_applied() {
    let mut rig = rig();
    let ex = get_part(&mut rig, DISPLAY_TEXT);
    assert_eq!(
        ex.body,
        r#"{"display_text":"controller","off_at_rest":true}"#
    );
    for (name, text, off_at_rest) in [
        ("en", DisplayText::En, true),
        ("fr", DisplayText::Fr, false),
        ("controller", DisplayText::Controller, true),
        ("fr", DisplayText::Fr, true),
        // What a settings file carries is what `GET` gave, put back as it is.
        ("es", DisplayText::Es, true),
        ("de", DisplayText::De, false),
        ("cs", DisplayText::Cs, true),
        ("nl", DisplayText::Nl, true),
        ("it", DisplayText::It, true),
        ("pt", DisplayText::Pt, true),
        ("hu", DisplayText::Hu, true),
    ] {
        let body = format!(r#"{{"display_text":"{name}","off_at_rest":{off_at_rest}}}"#);
        let ex = put_display_text(&mut rig, &body, true);
        sample("InstallerDisplayText", "stored", &ex);
        assert_eq!((ex.status, &ex.body), (200, &body));
        let ex = get_part(&mut rig, DISPLAY_TEXT);
        sample("InstallerDisplayText", "read", &ex);
        assert_eq!((ex.status, &ex.body), (200, &body));
        assert_eq!(rig.config.system().display_text, text, "without a restart");
        let expected = SystemConfig {
            display_text: text,
            display_off_at_rest: off_at_rest,
            ..stored_system()
        };
        assert_eq!(stored(&rig), expected);
    }
}

/// Spec `local-api` "Unknown language".
#[test]
fn scenario_display_text_unknown_language() {
    let mut rig = rig();
    for bad in ["ja", "zh", "ko", "", "EN", "Controller"] {
        let body = format!(r#"{{"display_text":"{bad}","off_at_rest":true}}"#);
        let ex = put_display_text(&mut rig, &body, true);
        sample("InstallerDisplayText", "unknown", &ex);
        let error = r#"{"error":{"code":"invalid_field","field":"display_text"}}"#;
        assert_eq!((ex.status, ex.body.as_str()), (422, error), "{body}");
    }
    for bad in [
        "{}",
        r#"{"display_text":"fr"}"#,
        r#"{"display_text":1,"off_at_rest":true}"#,
        r#"{"display_text":"fr","off_at_rest":0}"#,
        r#"{"display_text":"fr","off_at_rest":true,"hostname":"x"}"#,
    ] {
        let ex = put_display_text(&mut rig, bad, true);
        assert_eq!((ex.status, ex.body.as_str()), (400, INVALID_BODY), "{bad}");
    }
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), stored_system());
}

#[test]
fn scenario_display_text_storage_failure() {
    let mut rig = rig();
    let ex = put_display_text(
        &mut rig,
        r#"{"display_text":"fr","off_at_rest":true}"#,
        false,
    );
    sample("InstallerDisplayText", "storage_error", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"storage_error"}}"#)
    );
    assert_eq!(rig.config.system(), &stored_system());
    assert_eq!(stored(&rig), stored_system());
}

#[test]
fn scenario_voltage_stored() {
    let mut rig = rig();
    let ex = put_voltage(&mut rig, 240_000);
    sample("RestartRequired", "voltage", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (200, RESTART));
    let ex = get_part(&mut rig, VOLTAGE);
    sample("InstallerVoltage", "stored", &ex);
    assert_eq!(ex.body, r#"{"nominal_voltage_mv":240000}"#);
    for mv in [99_999, 260_001] {
        let ex = put_voltage(&mut rig, mv);
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (
                422,
                r#"{"error":{"code":"invalid_field","field":"nominal_voltage_mv","min":100000,"max":260000}}"#
            )
        );
    }
    for body in [
        "{}",
        r#"{"nominal_voltage_mv":"230000"}"#,
        r#"{"nominal_voltage_mv":230000,"hostname":"x"}"#,
    ] {
        let ex = put_part(&mut rig, VOLTAGE, body, true, &mut Vec::new());
        assert_eq!((ex.status, ex.body.as_str()), (400, INVALID_BODY), "{body}");
    }
    assert_eq!(stored(&rig).nominal_voltage_mv, 240_000);
}

#[test]
fn scenario_extra_host_names_refused() {
    let mut rig = rig();
    for name in ["localhost", "a.local", "UP.lan", "192.168.1.9"] {
        let ex = put_names(&mut rig, &format!(r#"["{name}"]"#));
        sample("InstallerHostNames", "refused_name", &ex);
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (
                422,
                r#"{"error":{"code":"invalid_field","field":"extra_host_names","min":1,"max":64}}"#
            ),
            "{name}"
        );
    }
    let five = r#"["a.lan","b.lan","c.lan","d.lan","e.lan"]"#;
    let long = format!(r#"["{}.lan"]"#, "a".repeat(61));
    for names in [five, &long, "null", r#"[,"a"]"#] {
        let ex = put_names(&mut rig, names);
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (400, INVALID_BODY),
            "{names}"
        );
    }
    let ex = put_part(&mut rig, HOST_NAMES, "{}", true, &mut Vec::new());
    assert_eq!((ex.status, ex.body.as_str()), (400, INVALID_BODY));
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), stored_system());
}

/// m3-settings-by-subject I3: whatever the Network page can store without a session, no web site's
/// name becomes one that Nova answers to.
#[test]
fn an_open_network_page_adds_no_name_of_a_web_site() {
    use crate::samples::{request, route};
    use api::error::ApiError;
    use api::guard::{check_host_origin, HostPolicy};

    let mut rig = rig().with_every_page_open();

    for (path, body, refusal) in [
        (
            HOST_NAMES,
            r#"{"extra_host_names":["evil.example"]}"#,
            Some(ApiError::Unauthorized),
        ),
        (
            SYSTEM,
            r#"{"hostname":"nova","sntp_server":"","extra_host_names":["evil.example"]}"#,
            Some(ApiError::InvalidBody),
        ),
        (
            SYSTEM,
            r#"{"hostname":"evil.example","sntp_server":""}"#,
            Some(ApiError::InvalidField {
                field: "hostname",
                min: None,
                max: None,
            }),
        ),
        // The page can store a host name, which has no dot.
        (SYSTEM, r#"{"hostname":"evil","sntp_server":""}"#, None),
    ] {
        let req = request("PUT", path, body);
        let Ok(Call::Installer(InstallerCall::PutSystem(gated), _)) = route(&req) else {
            panic!("not a PUT of the system record")
        };
        let update = rig.auth.open(gated, None, rig.h.now);
        assert_eq!(update.as_ref().err(), refusal.as_ref(), "{body}");
        if let Ok(update) = update {
            assert!(stage_system(&mut rig.config, rig.slots, update)
                .expect("staged")
                .is_none());
            rig.flash_all(true);
        }
    }
    let system = stored(&rig);
    assert_eq!(system.hostname.as_str(), "evil");
    let extra: Vec<&str> = system.extra_host_names.iter().map(|n| n.as_str()).collect();
    let policy = HostPolicy {
        hostname: &system.hostname,
        ipv4: &[],
        extra_host_names: &extra,
    };
    let refused = Err(ApiError::OriginRejected);
    assert_eq!(
        check_host_origin(&policy, Some(b"evil.example"), None),
        refused
    );
    assert_eq!(check_host_origin(&policy, Some(b"evse.lan"), None), Ok(()));
}

#[test]
fn system_storage_failure_changes_nothing() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let ex = put_system(&mut rig, BODY, false, &mut debug);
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
    let ex = put_system(&mut rig, BODY, true, &mut debug);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"busy"}}"#)
    );
    assert!(!rig.flash(true), "nothing staged");
    drop(hold);
    rig.config.factory_reset(rig.now());
    let ex = put_system(&mut rig, BODY, true, &mut debug);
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
    let refused = BODY.replace('}', &format!(r#","wifi_psk":"{new_psk}"}}"#));
    let responses = [
        get_system(&mut rig),
        put_system(&mut rig, BODY, true, &mut out),
        put_system(&mut rig, &refused, true, &mut out),
        get_system(&mut rig),
        rig.get_limits(),
    ];
    assert_eq!(stored(&rig).wifi_psk.expose(), PSK.as_bytes());
    out.extend(responses.iter().map(|ex| ex.body.clone()));
    out.push(format!("{:?}", rig.config));
    out.push(format!("{:?}", rig.config.system()));
    out.push(format!("{:?}", rig.applier));
    out.push(format!("{:?}", rig.channel));
    assert!(out.iter().any(|o| o.contains("wifi_psk_set")));
    for o in &out {
        assert!(!o.contains(PSK) && !o.contains(new_psk), "{o}");
    }
}

/// The store of a join as the `wifi` task runs it (D5 step 5): reset the result, stage the
/// Wi-Fi-only update, let the flash writer finish, read the verdict.
fn store_join(
    rig: &mut Rig,
    ssid: &str,
    psk: &str,
    flash_ok: bool,
) -> Result<(), api::error::ApiError> {
    use api::installer::stage_wifi_join;
    rig.system_results.clear();
    let ssid = heapless::String::<32>::try_from(ssid).expect("an SSID");
    let psk = config::Secret::<63>::from_bytes(psk.as_bytes()).expect("a password");
    stage_wifi_join(&mut rig.config, rig.slots, ssid, psk)?;
    rig.flash_all(flash_ok);
    rig.system_results.pop().expect("one verdict")
}

#[test]
fn a_join_store_changes_only_the_wifi_pair() {
    let mut before = stored_system();
    before.led.brightness_pct = 7;
    before.display_text = DisplayText::Fr;
    before.display_off_at_rest = false;
    before.wake.short_charge = true;
    let mut rig = Rig::bare(Some(32_000), Some(&before));
    store_join(&mut rig, "other", "", true).expect("an open network is stored");
    let expected = SystemConfig {
        wifi_ssid: "other".try_into().unwrap(),
        wifi_psk: config::Secret::empty(),
        ..before
    };
    assert_eq!(stored(&rig), expected);
    // A refused write leaves the record as it was.
    let mut rig = Rig::bare(Some(32_000), Some(&stored_system()));
    assert_eq!(
        store_join(&mut rig, "other", "other-passphrase", false),
        Err(api::error::ApiError::StorageError)
    );
    assert_eq!(stored(&rig), stored_system());
}

/// The two warnings about lost system values: the voltage, the extra host names.
fn lost(rig: &Rig) -> (bool, bool) {
    let warnings = rig.config.warnings();
    (
        warnings.system_unreadable,
        warnings.extra_host_names_dropped,
    )
}

/// A unit whose system record is `bytes`, with the Network page open and a client without a token.
fn unit_with(bytes: Vec<u8>) -> Rig {
    let mut flash = rig().flash;
    flash.insert(RecordKey::System as u8, bytes);
    Rig::boot(flash).with_open_pages(config::Pages::NETWORK)
}

/// `record` with its name `evse.lan` replaced by one that the rule refuses, and its CRC made right.
fn with_a_broken_name(record: &[u8]) -> Vec<u8> {
    let (body, _) = record.split_at(record.len() - 4);
    let at = body.windows(8).position(|w| w == b"evse.lan");
    let at = at.expect("the stored name");
    let mut body = body.to_vec();
    body[at..at + 8].copy_from_slice(b"ev.local");
    let mut crc = !0u32;
    for byte in &body {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    [body, (!crc).to_le_bytes().to_vec()].concat()
}

/// A write of one part of the record: whether the flash takes it, then whether it was stored.
type Write = fn(&mut Rig, bool) -> bool;

fn write_hostname(rig: &mut Rig, flash_ok: bool) -> bool {
    put_system(rig, BODY, flash_ok, &mut Vec::new()).status == 200
}

fn write_join(rig: &mut Rig, flash_ok: bool) -> bool {
    store_join(rig, "other", "passphrase-1", flash_ok).is_ok()
}

/// The default voltage, stored by a client with a session: a choice all the same.
fn write_voltage(rig: &mut Rig, flash_ok: bool) -> bool {
    rig.anonymous = false;
    let body = r#"{"nominal_voltage_mv":230000}"#;
    put_part(rig, VOLTAGE, body, flash_ok, &mut Vec::new()).status == 200
}

/// The empty list, stored by a client with a session: a choice all the same.
fn write_extra_names(rig: &mut Rig, flash_ok: bool) -> bool {
    rig.anonymous = false;
    let body = r#"{"extra_host_names":[]}"#;
    put_part(rig, HOST_NAMES, body, flash_ok, &mut Vec::new()).status == 200
}

/// m3-settings-by-subject: a lost value is a choice again only once it is stored itself. Each write
/// starts from a unit that lost it, is refused by the flash once, then stored, then reloaded.
#[test]
fn a_lost_value_stays_visible_until_it_is_stored() {
    let intact = rig().flash[&(RecordKey::System as u8)].clone();
    let mut unreadable = intact.clone();
    unreadable[10] ^= 1;
    let broken_list = with_a_broken_name(&intact);

    for (name, write, after_unreadable, after_broken_list) in [
        (
            "host name",
            write_hostname as Write,
            (true, false),
            (false, true),
        ),
        ("join", write_join, (true, false), (false, true)),
        ("voltage", write_voltage, (false, false), (false, true)),
        (
            "extra names",
            write_extra_names,
            (true, false),
            (false, false),
        ),
    ] {
        for (bytes, before, after) in [
            (&unreadable, (true, false), after_unreadable),
            (&broken_list, (false, true), after_broken_list),
            (&intact, (false, false), (false, false)),
        ] {
            let mut rig = unit_with(bytes.clone());
            assert_eq!(lost(&rig), before, "{name}");
            assert!(!write(&mut rig, false), "{name}: the flash refuses");
            assert_eq!(lost(&rig), before, "{name}: refused");
            assert!(write(&mut rig, true), "{name}");
            assert_eq!(lost(&rig), after, "{name}");
            let mut rig = Rig::boot(rig.flash);
            assert_eq!(lost(&rig), after, "{name}: after a restart");
            // Both values stored: nothing is left to warn of.
            assert!(write_voltage(&mut rig, true) && write_extra_names(&mut rig, true));
            assert_eq!(lost(&Rig::boot(rig.flash)), (false, false), "{name}");
        }
    }
}

mod either_order {
    use proptest::prelude::*;

    use super::*;

    #[derive(Debug, Clone)]
    enum Step {
        Names(&'static str),
        Voltage(u32),
        ExtraNames(&'static str),
        Join(&'static str, &'static str),
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            prop_oneof![Just("nova-a"), Just("nova-b")].prop_map(Step::Names),
            prop_oneof![Just(230_000), Just(240_000)].prop_map(Step::Voltage),
            prop_oneof![Just("x.lan"), Just("y.lan")].prop_map(Step::ExtraNames),
            (
                prop_oneof![Just("net-a"), Just("net-b")],
                prop_oneof![Just(""), Just("passphrase-1"), Just("passphrase-2")]
            )
                .prop_map(|(ssid, psk)| Step::Join(ssid, psk)),
        ]
    }

    proptest! {
        // I15 and m3-settings-by-subject D9, over any sequence: each route and the join change their
        // own part of the record only, and a refused write changes nothing.
        #[test]
        fn each_route_changes_its_own_part_of_the_record(
            steps in proptest::collection::vec((step(), any::<bool>()), 1..10),
            voltage_lost in any::<bool>(),
            extra_host_names_dropped in any::<bool>(),
        ) {
            let mut model = SystemConfig {
                voltage_lost,
                extra_host_names_dropped,
                display_text: DisplayText::Fr,
                display_off_at_rest: false,
                ..stored_system()
            };
            let mut rig = Rig::bare(Some(32_000), Some(&model));
            for (step, flash_ok) in steps {
                let mut next = model.clone();
                let (path, body) = match step {
                    Step::Names(hostname) => {
                        next.hostname = hostname.try_into().unwrap();
                        next.sntp_server.clear();
                        (SYSTEM, format!(r#"{{"hostname":"{hostname}","sntp_server":""}}"#))
                    }
                    Step::Voltage(mv) => {
                        next.nominal_voltage_mv = mv;
                        next.voltage_lost = false;
                        (VOLTAGE, format!(r#"{{"nominal_voltage_mv":{mv}}}"#))
                    }
                    Step::ExtraNames(name) => {
                        next.extra_host_names_dropped = false;
                        next.extra_host_names.clear();
                        next.extra_host_names.push(name.try_into().unwrap()).unwrap();
                        (HOST_NAMES, format!(r#"{{"extra_host_names":["{name}"]}}"#))
                    }
                    Step::Join(ssid, psk) => {
                        next.wifi_ssid = ssid.try_into().unwrap();
                        next.wifi_psk = config::Secret::from_bytes(psk.as_bytes()).unwrap();
                        prop_assert_eq!(store_join(&mut rig, ssid, psk, flash_ok).is_ok(), flash_ok);
                        ("", String::new())
                    }
                };
                if !path.is_empty() {
                    let ex = put_part(&mut rig, path, &body, flash_ok, &mut Vec::new());
                    prop_assert_eq!(ex.status == 200, flash_ok);
                }
                if flash_ok {
                    model = next;
                }
                prop_assert!(stored(&rig) == model);
            }
        }
    }
}
