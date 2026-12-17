//! `m1-setup-network` task 1.5: the join route's access check, body rules and reply, L1
//! (`local-api` "Wi-Fi join route" and the requirements of its body and its stored password).
use api::error::ApiError;
use api::route::{dispatch, Call, Request};
use api::wifi_join::{admit, render_reply, JoinRequest};
use api::ws::Interface;
use proptest::prelude::*;

use crate::installer::Rig;
use crate::samples::{error_exchange, exchange, request, sample, POLICY};

const PATH: &str = "/api/v1/installer/wifi-join";
const PSK: &str = "correct horse";

/// The route as the glue runs it: router, then `admit` with `stored` as the stored SSID.
fn join(
    rig: &mut Rig,
    interface: Interface,
    header: Option<&[u8]>,
    body: &str,
    stored: &str,
) -> Result<JoinRequest, ApiError> {
    let req = Request {
        authorization: header,
        ..request("POST", PATH, body)
    };
    let Call::WifiJoin(gated) = dispatch(&POLICY, &req)? else {
        panic!("not the join route")
    };
    let now = rig.now();
    admit(&mut rig.auth, gated, header, now, interface, stored)
}

fn session(
    rig: &mut Rig,
    interface: Interface,
    body: &str,
    stored: &str,
) -> Result<JoinRequest, ApiError> {
    let header = rig.authorization();
    join(rig, interface, Some(&header), body, stored)
}

#[test]
fn scenario_join_accepted() {
    let mut rig = Rig::new(Some(32_000), None);
    let body = format!(r#"{{"wifi_ssid":"home","wifi_psk":"{PSK}"}}"#);
    let request = session(&mut rig, Interface::AccessPoint, &body, "").expect("admitted");
    assert!(!request.via_station());
    assert_eq!(request.ssid.as_str(), "home");
    assert_eq!(request.psk.as_ref().unwrap().expose(), PSK.as_bytes());
    // The radio owner took it: 202 with the join number, and no password.
    let ex = exchange(|b| render_reply(Ok(1), b));
    sample("WifiJoinAccepted", "accepted", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (202, r#"{"join":1}"#));
    assert!(!ex.body.contains(PSK));
    // The request never formats its password (I13).
    assert!(!format!("{request:?}").contains(PSK));
}

#[test]
fn scenario_join_accepted_through_the_station() {
    let mut rig = Rig::new(Some(32_000), None);
    let body = format!(r#"{{"wifi_ssid":"home","wifi_psk":"{PSK}"}}"#);
    let request = session(&mut rig, Interface::Station, &body, "other").expect("admitted");
    // The glue reads the interface here to set `via_station`.
    assert!(request.via_station());
    assert_eq!(request.interface, Interface::Station);
}

#[test]
fn scenario_no_session() {
    let mut rig = Rig::new(Some(32_000), None);
    let body = format!(r#"{{"wifi_ssid":"home","wifi_psk":"{PSK}"}}"#);
    // No header, then a token that was never issued: no join starts.
    for header in [None, Some(&b"Bearer 00000000000000000000000000000000"[..])] {
        for interface in [Interface::AccessPoint, Interface::Station] {
            assert_eq!(
                join(&mut rig, interface, header, &body, "home").map(|_| ()),
                Err(ApiError::Unauthorized)
            );
        }
    }
    let ex = error_exchange(ApiError::Unauthorized);
    assert_eq!(ex.status, 401);
    // The body is read only after access control: a bad body without a session is 401, with
    // one 400, and a body that breaks a rule 422.
    assert_eq!(
        join(&mut rig, Interface::AccessPoint, None, "{}", "").map(|_| ()),
        Err(ApiError::Unauthorized)
    );
    assert_eq!(
        session(&mut rig, Interface::AccessPoint, "{}", "").map(|_| ()),
        Err(ApiError::InvalidBody)
    );
}

#[test]
fn scenario_invalid_ssid() {
    let mut rig = Rig::new(Some(32_000), None);
    let err = session(
        &mut rig,
        Interface::AccessPoint,
        r#"{"wifi_ssid":"","wifi_psk":"correct horse"}"#,
        "home",
    )
    .map(|_| ())
    .unwrap_err();
    let ex = error_exchange(err);
    sample("Error", "join_invalid_ssid", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (
            422,
            r#"{"error":{"code":"invalid_field","field":"wifi_ssid","min":1,"max":32}}"#
        )
    );
    assert!(!ex.body.contains(PSK));
}

#[test]
fn scenario_short_password() {
    let mut rig = Rig::new(Some(32_000), None);
    let err = session(
        &mut rig,
        Interface::Station,
        r#"{"wifi_ssid":"home","wifi_psk":"1234567"}"#,
        "home",
    )
    .map(|_| ())
    .unwrap_err();
    let ex = error_exchange(err);
    sample("Error", "join_short_password", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (
            422,
            r#"{"error":{"code":"invalid_field","field":"wifi_psk","min":8,"max":63}}"#
        )
    );
    assert!(!ex.body.contains("1234567"));
}

#[test]
fn scenario_join_while_a_scan_runs() {
    // The radio owner is busy (a scan, a join, an attempt, a retry or the cool-down, decided in
    // the `wifi` task): the handler answers 503 `busy` at once, and the request it admitted is
    // dropped without a join number.
    let mut rig = Rig::new(Some(32_000), None);
    let body = format!(r#"{{"wifi_ssid":"home","wifi_psk":"{PSK}"}}"#);
    let request = session(&mut rig, Interface::AccessPoint, &body, "home").expect("admitted");
    let mut taken = 0;
    let mailbox = |_: JoinRequest| -> Result<u32, ApiError> { Err(ApiError::Busy) };
    let ex = exchange(|b| render_reply(mailbox(request).inspect(|_| taken += 1), b));
    sample("Error", "join_busy", &ex);
    assert_eq!(taken, 0, "no join starts");
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"busy"}}"#)
    );
}

#[test]
fn scenario_stored_password_kept_only_for_the_stored_network() {
    let mut rig = Rig::new(Some(32_000), None);
    // Another SSID with no password: 422 `wifi_psk`, whatever the interface.
    for interface in [Interface::AccessPoint, Interface::Station] {
        let err = session(&mut rig, interface, r#"{"wifi_ssid":"neighbour"}"#, "home")
            .map(|_| ())
            .unwrap_err();
        let ex = error_exchange(err);
        sample("Error", "join_stored_password_for_another_network", &ex);
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (
                422,
                r#"{"error":{"code":"invalid_field","field":"wifi_psk"}}"#
            )
        );
    }
    // Same bytes only: SSIDs are case-sensitive, and nothing stored means nothing to reuse.
    for stored in ["Home", "home ", ""] {
        assert!(session(
            &mut rig,
            Interface::Station,
            r#"{"wifi_ssid":"home"}"#,
            stored
        )
        .is_err());
    }
    // The stored network again: the password stays the stored one (`None`).
    let again = session(
        &mut rig,
        Interface::Station,
        r#"{"wifi_ssid":"home"}"#,
        "home",
    )
    .unwrap();
    assert!(again.psk.is_none());
    // An open network is asked for with `""`, never by leaving the password out.
    let open = session(
        &mut rig,
        Interface::AccessPoint,
        r#"{"wifi_ssid":"cafe","wifi_psk":""}"#,
        "home",
    )
    .unwrap();
    assert!(!open.psk.unwrap().is_set());
}

#[test]
fn the_join_route_takes_a_post_with_json_only() {
    for (method, content_type, status) in [
        ("GET", Some(&b"application/json"[..]), 405),
        ("PUT", Some(&b"application/json"[..]), 405),
        ("POST", Some(&b"text/plain"[..]), 415),
        ("POST", None, 415),
    ] {
        let req = Request {
            method: method.as_bytes(),
            content_type,
            ..request("POST", PATH, "{}")
        };
        assert_eq!(
            dispatch(&POLICY, &req).unwrap_err().status(),
            status,
            "{method}"
        );
    }
    let big = format!(r#"{{"wifi_ssid":"{}"}}"#, "s".repeat(1100));
    let req = request("POST", PATH, &big);
    assert_eq!(dispatch(&POLICY, &req).unwrap_err().status(), 413);
}

proptest! {
    // I17: an absent password is admitted for exactly the stored SSID.
    #[test]
    fn a_missing_password_is_admitted_only_for_the_stored_ssid(
        ssid in "[a-c]{1,3}",
        stored in "[a-c]{0,3}",
        via_station in any::<bool>(),
    ) {
        let mut rig = Rig::new(Some(32_000), None);
        let interface = if via_station { Interface::Station } else { Interface::AccessPoint };
        let body = format!(r#"{{"wifi_ssid":"{ssid}"}}"#);
        let result = session(&mut rig, interface, &body, &stored);
        if ssid == stored {
            prop_assert!(result.expect("the stored network").psk.is_none());
        } else {
            prop_assert_eq!(
                result.map(|_| ()).unwrap_err(),
                ApiError::InvalidField { field: "wifi_psk", min: None, max: None }
            );
        }
    }
}

/// `m1-setup-network` task 3.4 (I9): the `wifi` task's status becomes `info.network.join` as one
/// value, so the outcome is never shown under another join's number.
#[test]
fn the_join_status_is_published_under_its_own_number() {
    use api::state::{JoinReason, JoinView};
    use config::wifi::{JoinMailbox, JoinReason as Why, ScanGate};
    use config::Secret;

    let mut mailbox = JoinMailbox::new();
    let mut gate = ScanGate::new();
    let none = Secret::<63>::empty();
    assert_eq!(mailbox.status().map(JoinView::from), None);
    mailbox.publish_idle(true);
    let mut run = |mailbox: &mut JoinMailbox, end: Option<Why>| {
        let n = mailbox
            .submit(false, b"home", Some(PSK.as_bytes()))
            .expect("submitted");
        mailbox
            .take_request(0, &mut gate, b"", &none)
            .expect("taken");
        assert_eq!(
            mailbox.status().map(JoinView::from),
            Some(JoinView::Joining { join: n })
        );
        match end {
            Some(why) => mailbox.finish_failed(why),
            None => {
                let mut ssid = config::wifi::Ssid::new();
                let mut psk = Secret::<63>::empty();
                mailbox.finish_joined(&mut ssid, &mut psk);
            }
        }
        gate.join_ended();
        n
    };
    let first = run(&mut mailbox, Some(Why::WrongPassword));
    assert_eq!(
        mailbox.status().map(JoinView::from),
        Some(JoinView::Failed {
            join: first,
            reason: JoinReason::WrongPassword
        })
    );
    let second = run(&mut mailbox, None);
    assert!(second > first);
    assert_eq!(
        mailbox.status().map(JoinView::from),
        Some(JoinView::Joined { join: second })
    );
    for (why, reason) in [
        (Why::NotFound, JoinReason::NotFound),
        (Why::NoAddress, JoinReason::NoAddress),
        (Why::NotSaved, JoinReason::NotSaved),
        (Why::Failed, JoinReason::Failed),
    ] {
        let n = run(&mut mailbox, Some(why));
        assert_eq!(
            mailbox.status().map(JoinView::from),
            Some(JoinView::Failed { join: n, reason })
        );
    }
}
