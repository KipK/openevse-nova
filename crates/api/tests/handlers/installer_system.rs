//! Task 4.5 and `m1-setup-network` 1.7: `installer/system` (one record, the stored Wi-Fi network
//! kept, extra host names validated by `config`), L1, through the [`Rig`] of `installer`.
use api::installer::{render_restart_required, render_system, stage_system};
use api::route::{Call, InstallerCall};
use config::{decode_system, validate_system, RecordKey, SystemConfig, SystemInput};
use evse_core::charger::{Command, Mode};

use crate::contract::assert_declared;
use crate::installer::Rig;
use crate::samples::{error_exchange, exchange, sample, Exchange};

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

pub fn rig() -> Rig {
    Rig::bare(Some(32_000), Some(&stored_system()))
}

fn stored(rig: &Rig) -> SystemConfig {
    decode_system(&rig.flash[&(RecordKey::System as u8)]).expect("a readable system record")
}

/// `PUT installer/system` as the glue runs it: router, session, stage, flash writer, verdict.
/// Pushes the `Debug` of the opened update to `debug`.
pub fn put_system(rig: &mut Rig, body: &str, flash_ok: bool, debug: &mut Vec<String>) -> Exchange {
    let staged = rig.installer_call("PUT", SYSTEM, body, |rig, call, authorized| {
        debug.push(format!("{call:?}"));
        let Call::Installer(InstallerCall::PutSystem(gated)) = call else {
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
    let ex = exchange(|b| render_restart_required(result, b));
    assert_declared("PUT", SYSTEM, &ex);
    ex
}

fn get_system(rig: &mut Rig) -> Exchange {
    let ex = rig
        .installer_call("GET", SYSTEM, "", |rig, call, authorized| {
            let Call::Installer(InstallerCall::GetSystem(gated)) = call else {
                panic!("not the system GET")
            };
            gated.open(authorized)?;
            Ok(exchange(|b| render_system(rig.config.system(), b)))
        })
        .unwrap_or_else(error_exchange);
    assert_declared("GET", SYSTEM, &ex);
    ex
}

const RESTART: &str = r#"{"restart_required":true}"#;

fn body(names: Option<&str>) -> String {
    let names = names.map_or(String::new(), |n| format!(r#","extra_host_names":{n}"#));
    format!(
        r#"{{"nominal_voltage_mv":230000,"hostname":"nova-attic","sntp_server":"pool.ntp.org"{names}}}"#
    )
}

#[test]
fn scenario_wi_fi_network_kept() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let ex = put_system(&mut rig, &body(Some("[]")), true, &mut debug);
    sample("RestartRequired", "network_kept", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (200, RESTART));
    let s = stored(&rig);
    assert_eq!(s.wifi_psk.expose(), PSK.as_bytes(), "the password is kept");
    assert_eq!(s.wifi_ssid.as_str(), "home", "the network is kept");
    assert_eq!(
        s.hostname.as_str(),
        "nova-attic",
        "the rest is the new document"
    );
    assert!(s.extra_host_names.is_empty());
    assert!(!ex.body.contains(PSK));
}

#[test]
fn scenario_wi_fi_fields_refused() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let fields = [
        r#","wifi_ssid":"other""#,
        r#","wifi_psk":"new-passphrase""#,
        r#","wifi_ssid":"home","wifi_psk":"""#,
        r#","wifi_ssid":"""#,
    ];
    for f in fields {
        let b = body(None).replace('}', &format!("{f}}}"));
        let ex = put_system(&mut rig, &b, true, &mut debug);
        sample("RestartRequired", "wifi_fields_refused", &ex);
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (400, r#"{"error":{"code":"invalid_body"}}"#),
            "{f}"
        );
        assert!(!ex.body.contains("new-passphrase"));
    }
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), stored_system());
}

#[test]
fn scenario_extra_host_names_stored() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let names = r#"["nova.lan","evse.example.org"]"#;
    let ex = put_system(&mut rig, &body(Some(names)), true, &mut debug);
    sample("RestartRequired", "extra_names", &ex);
    assert_eq!(ex.body, RESTART);
    let ex = get_system(&mut rig);
    sample("InstallerSystem", "extra_names", &ex);
    assert_eq!(
        ex.body,
        r#"{"nominal_voltage_mv":230000,"hostname":"nova-attic","extra_host_names":["nova.lan","evse.example.org"],"wifi_ssid":"home","wifi_psk_set":true,"sntp_server":"pool.ntp.org"}"#
    );
}

#[test]
fn extra_host_names_absent_are_kept() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let ex = put_system(&mut rig, &body(None), true, &mut debug);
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
fn scenario_loopback_extra_host_name() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let ex = put_system(&mut rig, &body(Some(r#"["localhost"]"#)), true, &mut debug);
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
    let ex = put_system(&mut rig, &body(Some(five)), true, &mut debug);
    sample("InstallerSystem", "too_many_extra_names", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (400, r#"{"error":{"code":"invalid_body"}}"#)
    );
    // A name over 64 bytes and an explicit null are 400 too.
    let long = format!(r#"["{}.lan"]"#, "a".repeat(61));
    for names in [long.as_str(), "null"] {
        let ex = put_system(&mut rig, &body(Some(names)), true, &mut debug);
        assert_eq!(ex.status, 400, "{names}");
    }
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), stored_system());
}

#[test]
fn scenario_list_that_starts_with_a_comma() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let ex = put_system(&mut rig, &body(Some(r#"[,"a"]"#)), true, &mut debug);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (400, r#"{"error":{"code":"invalid_body"}}"#)
    );
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), stored_system());
}

#[test]
fn system_storage_failure_changes_nothing() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let ex = put_system(&mut rig, &body(Some("[]")), false, &mut debug);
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
    let ex = put_system(&mut rig, &body(Some("[]")), true, &mut debug);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"busy"}}"#)
    );
    assert!(!rig.flash(true), "nothing staged");
    drop(hold);
    rig.config.factory_reset(rig.now());
    let ex = put_system(&mut rig, &body(Some("[]")), true, &mut debug);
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
    let refused = body(None).replace('}', &format!(r#","wifi_psk":"{new_psk}"}}"#));
    let responses = [
        get_system(&mut rig),
        put_system(&mut rig, &body(None), true, &mut out),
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
fn scenario_put_and_join_in_either_order() {
    // I15: the record ends with the PUT's settings and the join's network, whatever the order.
    for put_first in [true, false] {
        let mut rig = rig();
        let mut debug = Vec::new();
        let names = r#"["nova.lan"]"#;
        if put_first {
            assert_eq!(
                put_system(&mut rig, &body(Some(names)), true, &mut debug).status,
                200
            );
            store_join(&mut rig, "new-net", "new-passphrase", true).expect("stored");
        } else {
            store_join(&mut rig, "new-net", "new-passphrase", true).expect("stored");
            assert_eq!(
                put_system(&mut rig, &body(Some(names)), true, &mut debug).status,
                200
            );
        }
        let s = stored(&rig);
        assert_eq!(s.wifi_ssid.as_str(), "new-net", "put_first {put_first}");
        assert_eq!(s.wifi_psk.expose(), b"new-passphrase");
        assert_eq!(s.hostname.as_str(), "nova-attic");
        assert_eq!(s.extra_host_names.len(), 1);
        assert_eq!(s.extra_host_names[0].as_str(), "nova.lan");
    }
}

#[test]
fn a_join_store_changes_only_the_wifi_pair() {
    let mut rig = rig();
    store_join(&mut rig, "other", "", true).expect("an open network is stored");
    let before = stored_system();
    let s = stored(&rig);
    assert_eq!(s.wifi_ssid.as_str(), "other");
    assert!(!s.wifi_psk.is_set());
    assert_eq!(
        (
            s.nominal_voltage_mv,
            &s.hostname,
            &s.sntp_server,
            &s.extra_host_names
        ),
        (
            before.nominal_voltage_mv,
            &before.hostname,
            &before.sntp_server,
            &before.extra_host_names
        )
    );
    // A refused write leaves the record as it was.
    let mut rig = Rig::bare(Some(32_000), Some(&stored_system()));
    assert_eq!(
        store_join(&mut rig, "other", "other-passphrase", false),
        Err(api::error::ApiError::StorageError)
    );
    assert_eq!(stored(&rig), stored_system());
}

mod either_order {
    use proptest::prelude::*;

    use super::*;

    #[derive(Debug, Clone)]
    enum Step {
        Put {
            hostname: &'static str,
            names: bool,
        },
        Join {
            ssid: &'static str,
            psk: &'static str,
        },
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            (prop_oneof![Just("nova-a"), Just("nova-b")], any::<bool>())
                .prop_map(|(hostname, names)| Step::Put { hostname, names }),
            (
                prop_oneof![Just("net-a"), Just("net-b")],
                prop_oneof![Just(""), Just("passphrase-1"), Just("passphrase-2")]
            )
                .prop_map(|(ssid, psk)| Step::Join { ssid, psk }),
        ]
    }

    proptest! {
        // I15 over any sequence: a PUT never changes the Wi-Fi pair, a join never changes
        // another field, and a refused write changes nothing.
        #[test]
        fn a_put_never_changes_the_network_and_a_join_never_another_field(
            steps in proptest::collection::vec((step(), any::<bool>()), 1..8),
        ) {
            let mut rig = rig();
            let mut model = stored_system();
            for (step, flash_ok) in steps {
                match step {
                    Step::Put { hostname, names } => {
                        let list = names.then_some(r#"["x.lan"]"#);
                        let body = body(list).replace("nova-attic", hostname);
                        let ex = put_system(&mut rig, &body, flash_ok, &mut Vec::new());
                        if flash_ok {
                            prop_assert_eq!(ex.status, 200);
                            model.hostname = heapless::String::try_from(hostname).unwrap();
                            if names {
                                model.extra_host_names =
                                    heapless::Vec::from_slice(&[heapless::String::try_from("x.lan").unwrap()]).unwrap();
                            }
                        }
                    }
                    Step::Join { ssid, psk } => {
                        let r = store_join(&mut rig, ssid, psk, flash_ok);
                        if flash_ok {
                            prop_assert_eq!(r, Ok(()));
                            model.wifi_ssid = heapless::String::try_from(ssid).unwrap();
                            model.wifi_psk = config::Secret::from_bytes(psk.as_bytes()).unwrap();
                        }
                    }
                }
                prop_assert!(stored(&rig) == model);
            }
        }
    }
}
