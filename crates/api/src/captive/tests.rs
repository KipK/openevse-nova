use core::net::Ipv4Addr;
use std::format;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

use proptest::prelude::*;

use super::*;
use crate::error::ApiError;
use crate::guard::check_host_origin;

// ---- DNS (design D1, D2; invariant I5) ----

const A: u16 = 1;
const AAAA: u16 = 28;

fn query(name: &str, qtype: u16) -> Vec<u8> {
    let mut q = vec![0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.') {
        q.push(u8::try_from(label.len()).unwrap());
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&qtype.to_be_bytes());
    q.extend_from_slice(&1u16.to_be_bytes()); // IN
    q
}

fn reply_of(q: &[u8]) -> Option<Vec<u8>> {
    let mut out = [0u8; 600];
    dns_reply(q, &mut out).map(|n| out[..n].to_vec())
}

/// The A answers of a reply, as (TTL, address): each record is a name (uncompressed or a
/// pointer), type, class, TTL, length 4, address. `at` is the end of the echoed questions.
fn answers(reply: &[u8], at: usize) -> Vec<(u32, [u8; 4])> {
    let ancount = usize::from(u16::from_be_bytes([reply[6], reply[7]]));
    let mut at = at;
    let mut found = Vec::new();
    for _ in 0..ancount {
        while reply[at] != 0 && reply[at] & 0xc0 != 0xc0 {
            at += 1 + usize::from(reply[at]);
        }
        at += if reply[at] == 0 { 1 } else { 2 };
        assert_eq!(&reply[at..at + 2], &A.to_be_bytes());
        let ttl = u32::from_be_bytes(reply[at + 4..at + 8].try_into().unwrap());
        assert_eq!(&reply[at + 8..at + 10], &4u16.to_be_bytes());
        found.push((ttl, reply[at + 10..at + 14].try_into().unwrap()));
        at += 14;
    }
    assert_eq!(at, reply.len(), "no byte after the answers");
    found
}

#[test]
fn scenario_probe_host_lookup() {
    let q = query("connectivitycheck.gstatic.com", A);
    let r = reply_of(&q).expect("an answer");
    assert_eq!(&r[..2], &[0x12, 0x34], "same id");
    assert!(r[2] & 0x80 != 0, "a response");
    assert_eq!(r[3] & 0x0f, 0, "NOERROR");
    assert_eq!(answers(&r, q.len()), [(10, [192, 168, 4, 1])]);
}

#[test]
fn scenario_ipv6_lookup() {
    let q = query("connectivitycheck.gstatic.com", AAAA);
    let r = reply_of(&q).expect("an answer");
    assert_eq!(r[3] & 0x0f, 0, "NOERROR");
    assert_eq!(u16::from_be_bytes([r[6], r[7]]), 0, "no answer record");
}

#[test]
fn scenario_malformed_query() {
    let mut out = [0u8; 600];
    assert_eq!(dns_reply(&[], &mut out), None);
    assert_eq!(dns_reply(&[1, 2, 3], &mut out), None);
    // A question whose name runs past the datagram.
    let mut q = query("example.com", A);
    q.truncate(q.len() - 6);
    assert_eq!(dns_reply(&q, &mut out), None);
    // A response is never answered.
    let mut r = query("example.com", A);
    r[2] |= 0x80;
    assert_eq!(dns_reply(&r, &mut out), None);
    // No question, and many: nothing, so a spoofed query cannot be amplified.
    for count in [0u8, 2, 20] {
        let mut q = query("example.com", A);
        let question = q[12..].to_vec();
        for _ in 1..count {
            q.extend_from_slice(&question);
        }
        q[5] = count;
        assert_eq!(dns_reply(&q, &mut out), None, "{count} questions");
    }
    // Over 512 B.
    let mut big = query("example.com", A);
    big.resize(DNS_MAX + 1, 0);
    assert_eq!(dns_reply(&big, &mut out), None);
}

#[test]
fn a_small_output_buffer_gives_no_answer_instead_of_a_cut_one() {
    let q = query("example.com", A);
    for len in 0..q.len() + 16 {
        let mut out = vec![0u8; len];
        assert_eq!(dns_reply(&q, &mut out), None, "{len}");
    }
}

proptest! {
    // I5: no panic, never over 512 B, every A answer is 192.168.4.1.
    #[test]
    fn dns_reply_is_total_and_bounded(bytes in proptest::collection::vec(any::<u8>(), 0..700)) {
        let mut out = [0u8; 700];
        if let Some(n) = dns_reply(&bytes, &mut out) {
            prop_assert!(n <= DNS_MAX);
            prop_assert!(n >= 12);
        }
    }

    #[test]
    fn every_a_answer_is_the_access_point(
        labels in proptest::collection::vec("[a-z0-9-]{1,20}", 1..4),
        qtype in prop_oneof![Just(A), Just(AAAA), any::<u16>()],
        extra_questions in 0usize..3,
    ) {
        let name = labels.join(".");
        let mut q = query(&name, qtype);
        // Further questions, to answer more than one.
        let first = q[12..].to_vec();
        for _ in 0..extra_questions {
            q.extend_from_slice(&first);
        }
        q[5] = u8::try_from(1 + extra_questions).unwrap();
        let mut out = [0u8; DNS_MAX];
        let reply = dns_reply(&q, &mut out);
        // Only a single question is answered.
        prop_assert_eq!(reply.is_some(), extra_questions == 0 && !q.is_empty());
        if let Some(n) = reply {
            prop_assert!(n <= DNS_MAX);
            let found = answers(&out[..n], q.len());
            prop_assert!(found.len() <= 1 + extra_questions);
            for (_, address) in found {
                prop_assert_eq!(address, [192, 168, 4, 1]);
            }
        }
    }
}

// ---- captive HTTP answers (design D3; invariants I1, I2, I3, I6, I19) ----

const NOVA: &str = "nova-a1b2c3";
const STATION: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 50);

fn classify_on(
    interface: Interface,
    method: &str,
    host: Option<&str>,
    path: &str,
) -> Option<CaptiveAnswer> {
    let mut slot = [Ipv4Addr::UNSPECIFIED];
    let policy = HostPolicy::for_interface(interface, NOVA, Some(STATION), &[], &mut slot);
    classify(
        interface,
        &policy,
        method.as_bytes(),
        host.map(str::as_bytes),
        path.as_bytes(),
    )
}

fn on_ap(method: &str, host: Option<&str>, path: &str) -> Option<CaptiveAnswer> {
    classify_on(Interface::AccessPoint, method, host, path)
}

#[test]
fn scenario_address_typed_in_a_browser() {
    let a = on_ap("GET", Some("example.com"), "/news").expect("captive");
    assert_eq!(a, CaptiveAnswer::Root);
    let bytes = std::str::from_utf8(a.bytes()).unwrap();
    assert!(bytes.starts_with("HTTP/1.1 302 "));
    assert!(bytes.contains("\r\nLocation: http://192.168.4.1/\r\n"));
}

#[test]
fn the_location_is_the_one_of_the_static_bytes() {
    for answer in [CaptiveAnswer::Portal, CaptiveAnswer::Root] {
        let text = std::str::from_utf8(answer.bytes()).unwrap();
        assert!(text.contains(&format!("\r\nLocation: {}\r\n", answer.location())));
        for header in [
            "Cache-Control: no-store",
            "Connection: close",
            "Content-Length: 0",
        ] {
            assert!(text.contains(&format!("\r\n{header}\r\n")), "{header}");
        }
    }
}

#[test]
fn scenario_api_path_under_a_foreign_host() {
    assert_eq!(on_ap("GET", Some("evil.example"), "/api/v1/state"), None);
    assert_eq!(on_ap("GET", Some("evil.example"), "/debug/stats"), None);
    assert_eq!(
        on_ap("GET", Some("evil.example"), "/api/v1/state?a=b"),
        None
    );
}

#[test]
fn scenario_write_under_a_foreign_host() {
    for method in ["POST", "PUT", "DELETE", "PATCH", "OPTIONS", "get", ""] {
        assert_eq!(on_ap(method, Some("evil.example"), "/"), None, "{method}");
    }
}

#[test]
fn scenario_foreign_host_through_the_station() {
    assert_eq!(
        classify_on(
            Interface::Station,
            "GET",
            Some("connectivitycheck.gstatic.com"),
            "/generate_204"
        ),
        None
    );
}

#[test]
fn scenario_missing_host() {
    assert_eq!(on_ap("GET", None, "/"), None);
}

#[test]
fn scenario_phone_probe() {
    let a = on_ap(
        "GET",
        Some("connectivitycheck.gstatic.com"),
        "/generate_204",
    )
    .expect("captive");
    assert_eq!(a, CaptiveAnswer::Portal);
    let text = std::str::from_utf8(a.bytes()).unwrap();
    assert!(text.contains("\r\nLocation: http://192.168.4.1/?portal\r\n"));
    assert!(text.contains("\r\nConnection: close\r\n"));
    assert!(text.contains("\r\nCache-Control: no-store\r\n"));
    assert!(text.ends_with("\r\n\r\n"), "no body");
}

#[test]
fn scenario_apple_probe() {
    for (host, path) in [
        ("captive.apple.com", "/hotspot-detect.html"),
        ("captive.apple.com", "/library/test/success.html"),
        ("www.msftconnecttest.com", "/connecttest.txt"),
        ("www.msftncsi.com", "/ncsi.txt"),
        ("clients3.google.com", "/gen_204"),
        ("connectivitycheck.gstatic.com", "/generate_204?x=1"),
    ] {
        assert_eq!(
            on_ap("HEAD", Some(host), path),
            Some(CaptiveAnswer::Portal),
            "{path}"
        );
    }
}

#[test]
fn scenario_rebinding_host_on_the_ui() {
    // Through the station the guard's 403 stands: nothing is redirected.
    assert_eq!(
        classify_on(Interface::Station, "GET", Some("evil.example"), "/"),
        None
    );
    let mut slot = [Ipv4Addr::UNSPECIFIED];
    let policy = HostPolicy::for_interface(Interface::Station, NOVA, Some(STATION), &[], &mut slot);
    assert_eq!(
        check_host_origin(&policy, Some(b"evil.example"), None),
        Err(ApiError::OriginRejected)
    );
}

#[test]
fn scenario_foreign_host_on_the_ui_through_the_access_point() {
    assert_eq!(
        on_ap("GET", Some("evil.example"), "/"),
        Some(CaptiveAnswer::Root)
    );
}

#[test]
fn an_allowed_host_is_never_captive() {
    for host in [NOVA, "nova-a1b2c3.local", "192.168.4.1", "192.168.4.1:80"] {
        assert_eq!(on_ap("GET", Some(host), "/generate_204"), None, "{host}");
    }
}

#[test]
fn an_over_long_host_keeps_its_403() {
    let long = "a".repeat(guard::MAX_HOST + 1);
    assert_eq!(on_ap("GET", Some(&long), "/"), None);
    let at_bound = "a".repeat(guard::MAX_HOST);
    assert_eq!(
        on_ap("GET", Some(&at_bound), "/"),
        Some(CaptiveAnswer::Root)
    );
}

#[test]
fn scenario_access_point_address_through_the_station() {
    // I19, `local-api` "Access point address through the station": the access point is up beside
    // a connected station and a request arrives through the station with Host 192.168.4.1.
    let mut slot = [Ipv4Addr::UNSPECIFIED];
    let station =
        HostPolicy::for_interface(Interface::Station, NOVA, Some(STATION), &[], &mut slot);
    for host in ["192.168.4.1", "192.168.4.1:8080"] {
        assert_eq!(
            check_host_origin(&station, Some(host.as_bytes()), None),
            Err(ApiError::OriginRejected),
            "{host}"
        );
    }
    assert_eq!(
        check_host_origin(&station, Some(b"192.168.4.1"), Some(b"http://192.168.4.1")),
        Err(ApiError::OriginRejected)
    );
    assert_eq!(
        check_host_origin(&station, Some(b"192.168.1.50"), None),
        Ok(())
    );
    // The station's name and address are refused through the access point.
    let mut slot = [Ipv4Addr::UNSPECIFIED];
    let ap = HostPolicy::for_interface(Interface::AccessPoint, NOVA, Some(STATION), &[], &mut slot);
    assert_eq!(
        check_host_origin(&ap, Some(b"192.168.1.50"), None),
        Err(ApiError::OriginRejected)
    );
    assert_eq!(check_host_origin(&ap, Some(b"192.168.4.1"), None), Ok(()));
    assert_eq!(
        check_host_origin(&ap, Some(b"nova-a1b2c3.local"), None),
        Ok(())
    );
}

#[test]
fn a_station_that_is_down_has_no_address() {
    let mut slot = [Ipv4Addr::UNSPECIFIED];
    let station = HostPolicy::for_interface(Interface::Station, NOVA, None, &[], &mut slot);
    assert!(station.ipv4.is_empty());
    assert_eq!(
        check_host_origin(&station, Some(b"0.0.0.0"), None),
        Err(ApiError::OriginRejected)
    );
}

fn interface() -> impl Strategy<Value = Interface> {
    prop_oneof![Just(Interface::Station), Just(Interface::AccessPoint)]
}

fn method() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("GET".to_string()),
        Just("HEAD".to_string()),
        Just("POST".to_string()),
        Just("PUT".to_string()),
        "[A-Za-z]{0,8}",
    ]
}

fn path() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("/".to_string()),
        Just("/generate_204".to_string()),
        Just("/hotspot-detect.html".to_string()),
        Just("/api/v1/state".to_string()),
        Just("/api/".to_string()),
        Just("/debug/stats".to_string()),
        Just("/%61pi/v1/state".to_string()),
        Just("/api%2Fv1/state".to_string()),
        Just("/api".to_string()),
        "/(api|debug)/[a-z0-9/%?=._-]{0,30}",
        "/[a-z0-9/%?=._-]{0,60}",
        any::<Vec<u8>>().prop_map(|b| b.into_iter().map(char::from).collect()),
    ]
}

fn host() -> impl Strategy<Value = Option<String>> {
    prop_oneof![
        Just(None),
        Just(Some("nova-a1b2c3".to_string())),
        Just(Some("192.168.4.1".to_string())),
        Just(Some("192.168.1.50".to_string())),
        Just(Some("evil.example".to_string())),
        Just(Some("evil.example.".to_string())),
        Just(Some("nova-a1b2c3.local.".to_string())),
        Just(Some(String::new())),
        "[a-z0-9.:-]{0,100}".prop_map(Some),
    ]
}

proptest! {
    // I1, I2, I3, I6 over interfaces, methods, paths and hosts.
    #[test]
    fn captive_answers_never_carry_data(
        interface in interface(),
        m in method(),
        h in host(),
        p in path(),
    ) {
        let mut slot = [Ipv4Addr::UNSPECIFIED];
        let policy = HostPolicy::for_interface(interface, NOVA, Some(STATION), &[], &mut slot);
        let answer = classify(
            interface,
            &policy,
            m.as_bytes(),
            h.as_deref().map(str::as_bytes),
            p.as_bytes(),
        );
        let Some(answer) = answer else { return Ok(()) };
        // I1, I6: only through the access point.
        prop_assert_eq!(interface, Interface::AccessPoint);
        // I3: never for an API or debug path.
        prop_assert!(!p.starts_with("/api/") && !p.starts_with("/debug/"));
        // Only GET and HEAD, only for a present host that the guard refuses.
        prop_assert!(m == "GET" || m == "HEAD");
        let h = h.expect("a host");
        prop_assert!(h.len() <= guard::MAX_HOST);
        prop_assert!(!guard::host_allowed(&policy, h.as_bytes()));
        // I2: a 302 with no body, closing the connection.
        let bytes = answer.bytes();
        let (head, body) = bytes
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|i| bytes.split_at(i + 4))
            .expect("a head");
        prop_assert!(head.starts_with(b"HTTP/1.1 302 "));
        prop_assert!(body.is_empty());
        let text = std::str::from_utf8(head).unwrap();
        prop_assert!(text.contains("\r\nConnection: close\r\n"));
        prop_assert!(text.contains("\r\nCache-Control: no-store\r\n"));
        prop_assert!(text.contains("\r\nContent-Length: 0\r\n"));
    }

    // I19 as a property: the device address of the other interface is never allowed.
    #[test]
    fn the_other_interfaces_address_is_refused(host_port in proptest::option::of(0u16..=65535)) {
        let suffix = host_port.map(|p| std::format!(":{p}")).unwrap_or_default();
        let mut slot = [Ipv4Addr::UNSPECIFIED];
        let station = HostPolicy::for_interface(Interface::Station, NOVA, Some(STATION), &[], &mut slot);
        let host = std::format!("192.168.4.1{suffix}");
        prop_assert_eq!(
            check_host_origin(&station, Some(host.as_bytes()), None),
            Err(ApiError::OriginRejected)
        );
        let mut slot = [Ipv4Addr::UNSPECIFIED];
        let ap = HostPolicy::for_interface(Interface::AccessPoint, NOVA, Some(STATION), &[], &mut slot);
        let host = std::format!("192.168.1.50{suffix}");
        prop_assert_eq!(
            check_host_origin(&ap, Some(host.as_bytes()), None),
            Err(ApiError::OriginRejected)
        );
    }
}
