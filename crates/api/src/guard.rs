//! Cross-origin and size guards over borrowed request metadata (design D8, D9).
//! Pure functions: no server types, no allocation, total over arbitrary bytes.

use core::net::Ipv4Addr;

use crate::error::ApiError;
use crate::ws::Interface;

/// Largest accepted request body.
pub const MAX_BODY: usize = 1024;
/// The body of a broker certificate, the one longer body (`m6-mqtt-tls`).
pub const MAX_CERTIFICATE_BODY: usize = config::CERTIFICATE_MAX;
/// Largest accepted request path (including any query).
pub const MAX_PATH: usize = 64;
/// Raw Host header: a 64 B name, `:` and a port of up to 5 digits (design D8).
pub const MAX_HOST: usize = 70;
/// A host name after the port is stripped (design D8).
pub const MAX_HOST_NAME: usize = 64;
pub const MAX_ORIGIN: usize = 128;
pub const MAX_AUTHORIZATION: usize = 80;

/// The provisioning access point's address (design D3): the only device address on that interface.
pub const AP_ADDRESS: Ipv4Addr = Ipv4Addr::new(192, 168, 4, 1);

/// The names this device answers to, supplied by the firmware per request.
///
/// Every name in it must have been checked: the extra host names come only from a decoded
/// system record (`config::decode_system`, which validates them with
/// `config::is_valid_host_name`) or from `config::validate_system`. A name from any other
/// source could widen the Host and Origin allow-list (design D9).
#[derive(Debug, Clone, Copy)]
pub struct HostPolicy<'a> {
    /// Lowercase hostname without the `.local` suffix; empty disables the name match.
    pub hostname: &'a str,
    /// Current IPv4 addresses of the device.
    pub ipv4: &'a [Ipv4Addr],
    /// The installer's extra host names, from the decoded system record at boot.
    pub extra_host_names: &'a [&'a str],
}

impl<'a> HostPolicy<'a> {
    /// The allow-list for a request that came through `interface` (design D3, safety review 0.9
    /// S4): the device address is that of the interface, [`AP_ADDRESS`] on the access point and
    /// `station_ipv4` on the station (none while the station is down), never both. The names stay
    /// the same on both. `slot` holds the one address for the borrow.
    pub fn for_interface(
        interface: Interface,
        hostname: &'a str,
        station_ipv4: Option<Ipv4Addr>,
        extra_host_names: &'a [&'a str],
        slot: &'a mut [Ipv4Addr; 1],
    ) -> Self {
        let address = match interface {
            Interface::AccessPoint => Some(AP_ADDRESS),
            Interface::Station => station_ipv4,
        };
        let ipv4: &'a [Ipv4Addr] = match address {
            Some(a) => {
                slot[0] = a;
                slot
            }
            None => &[],
        };
        Self {
            hostname,
            ipv4,
            extra_host_names,
        }
    }
}

/// Host allow-list and Origin rule, for every method and for the WebSocket upgrade.
///
/// A missing Host is refused: an HTTP/1.1 client always sends one, and it cannot match anyway.
/// A missing Origin is allowed (curl, Home Assistant).
pub fn check_host_origin(
    policy: &HostPolicy,
    host: Option<&[u8]>,
    origin: Option<&[u8]>,
) -> Result<(), ApiError> {
    let host = host.filter(|h| h.len() <= MAX_HOST);
    if !host.is_some_and(|h| host_allowed(policy, h)) {
        return Err(ApiError::OriginRejected);
    }
    match origin {
        None => Ok(()),
        Some(o) if o.len() <= MAX_ORIGIN && origin_allowed(policy, o) => Ok(()),
        Some(_) => Err(ApiError::OriginRejected),
    }
}

/// `http://` or `https://` plus an allowed host, any port. `null`, other schemes and any
/// path are refused. `https` is for a TLS-terminating proxy and M6; it does not widen the
/// name set (design D9).
fn origin_allowed(policy: &HostPolicy, origin: &[u8]) -> bool {
    origin
        .strip_prefix(b"http://")
        .or_else(|| origin.strip_prefix(b"https://"))
        .is_some_and(|authority| host_allowed(policy, authority))
}

/// Compared case-insensitively, port stripped. A trailing dot never matches.
pub(crate) fn host_allowed(policy: &HostPolicy, authority: &[u8]) -> bool {
    let Some(host) = strip_port(authority) else {
        return false;
    };
    if host.is_empty() || host.len() > MAX_HOST_NAME {
        return false;
    }
    if let Some(ip) = parse_ipv4(host) {
        return policy.ipv4.contains(&ip);
    }
    let name = policy.hostname;
    let own =
        !name.is_empty() && (joined_eq(host, name, None) || joined_eq(host, name, Some("local")));
    own || policy
        .extra_host_names
        .iter()
        .any(|n| joined_eq(host, n, None))
}

/// `host` equals `name` or `name.suffix`, ASCII case-insensitively and exactly: no prefix
/// or suffix matching.
fn joined_eq(host: &[u8], name: &str, suffix: Option<&str>) -> bool {
    let name = name.as_bytes();
    match suffix {
        None => host.eq_ignore_ascii_case(name),
        Some(s) => host
            .split_at_checked(name.len())
            .is_some_and(|(stem, rest)| {
                stem.eq_ignore_ascii_case(name)
                    && rest.split_first().is_some_and(|(&dot, tail)| {
                        dot == b'.' && tail.eq_ignore_ascii_case(s.as_bytes())
                    })
            }),
    }
}

/// Drops a `:port` (1 to 5 digits, at most 65535). `None` for a malformed port.
fn strip_port(authority: &[u8]) -> Option<&[u8]> {
    let Some(colon) = authority.iter().rposition(|&b| b == b':') else {
        return Some(authority);
    };
    let (host, port) = authority.split_at_checked(colon)?;
    let port = port.get(1..)?; // past the colon
    let valid = (1..=5).contains(&port.len())
        && port.iter().all(u8::is_ascii_digit)
        && port.iter().fold(0u32, |n, &d| n * 10 + u32::from(d - b'0')) <= 65535;
    valid.then_some(host)
}

/// Strict dotted quad: four decimal parts of 1 to 3 digits, no leading zeros, each at most 255.
fn parse_ipv4(host: &[u8]) -> Option<Ipv4Addr> {
    let mut out = [0u8; 4];
    let mut parts = host.split(|&b| b == b'.');
    for slot in &mut out {
        let p = parts.next()?;
        let valid = (1..=3).contains(&p.len())
            && p.iter().all(u8::is_ascii_digit)
            && (p.len() == 1 || p[0] != b'0');
        if !valid {
            return None;
        }
        *slot = u8::try_from(p.iter().fold(0u32, |n, &d| n * 10 + u32::from(d - b'0'))).ok()?;
    }
    parts.next().is_none().then(|| Ipv4Addr::from(out))
}

/// Writes need exactly `application/json`, case-insensitive, with at most `charset=utf-8`.
/// Anything else (look-alikes, other parameters, a missing header) is 415.
pub fn check_content_type(content_type: Option<&[u8]>) -> Result<(), ApiError> {
    let ok = content_type.is_some_and(|ct| {
        let mut parts = ct.split(|&b| b == b';');
        let media = parts.next().map(<[u8]>::trim_ascii);
        let param = parts.next().map(<[u8]>::trim_ascii);
        media.is_some_and(|m| m.eq_ignore_ascii_case(b"application/json"))
            && param.is_none_or(|p| p.eq_ignore_ascii_case(b"charset=utf-8"))
            && parts.next().is_none()
    });
    if ok {
        Ok(())
    } else {
        Err(ApiError::UnsupportedMediaType)
    }
}

/// A certificate comes in DER: exactly `application/octet-stream`, without a parameter.
pub fn check_certificate_type(content_type: Option<&[u8]>) -> Result<(), ApiError> {
    if content_type.is_some_and(|ct| ct.eq_ignore_ascii_case(b"application/octet-stream")) {
        Ok(())
    } else {
        Err(ApiError::UnsupportedMediaType)
    }
}

pub fn check_body_len(len: usize) -> Result<(), ApiError> {
    if len > MAX_BODY {
        Err(ApiError::BodyTooLarge)
    } else {
        Ok(())
    }
}

/// An `Authorization` header over its bound is 401, before any token comparison.
pub fn check_authorization_len(authorization: Option<&[u8]>) -> Result<(), ApiError> {
    if authorization.is_some_and(|a| a.len() > MAX_AUTHORIZATION) {
        Err(ApiError::Unauthorized)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const POLICY: HostPolicy = HostPolicy {
        hostname: "nova-a1b2c3",
        ipv4: &[Ipv4Addr::new(192, 168, 1, 50)],
        extra_host_names: &[],
    };

    fn hdr(h: &str, o: Option<&str>) -> Result<(), ApiError> {
        check_host_origin(&POLICY, Some(h.as_bytes()), o.map(str::as_bytes))
    }

    #[test]
    fn scenario_csrf_from_another_site() {
        assert_eq!(
            hdr("nova-a1b2c3.local", Some("http://evil.example")),
            Err(ApiError::OriginRejected)
        );
        assert_eq!(ApiError::OriginRejected.status(), 403);
        assert_eq!(ApiError::OriginRejected.code(), "origin_rejected");
    }

    #[test]
    fn scenario_dns_rebinding() {
        assert_eq!(hdr("evil.example", None), Err(ApiError::OriginRejected));
        assert_eq!(hdr("192.168.1.99", None), Err(ApiError::OriginRejected));
        assert_eq!(
            check_host_origin(&POLICY, None, None),
            Err(ApiError::OriginRejected)
        );
    }

    #[test]
    fn scenario_host_with_a_trailing_dot() {
        for h in [
            "nova-a1b2c3.local.",
            "nova-a1b2c3.",
            "192.168.1.50.",
            "nova-a1b2c3.local.:80",
        ] {
            assert_eq!(hdr(h, None), Err(ApiError::OriginRejected), "{h}");
        }
    }

    #[test]
    fn scenario_non_browser_client() {
        assert_eq!(hdr("NOVA-A1B2C3.local", None), Ok(()));
        assert_eq!(hdr("nova-a1b2c3", None), Ok(()));
        assert_eq!(hdr("192.168.1.50:8080", None), Ok(()));
        assert_eq!(hdr("Nova-A1B2C3.LOCAL:80", None), Ok(()));
    }

    #[test]
    fn same_site_origin_is_allowed_on_any_port() {
        assert_eq!(
            hdr("nova-a1b2c3.local", Some("http://nova-a1b2c3.local")),
            Ok(())
        );
        assert_eq!(
            hdr("192.168.1.50", Some("http://192.168.1.50:5173")),
            Ok(())
        );
    }

    #[test]
    fn scenario_origin_null_is_refused() {
        assert_eq!(
            hdr("nova-a1b2c3.local", Some("null")),
            Err(ApiError::OriginRejected)
        );
    }

    #[test]
    fn scenario_ws_upgrade_with_a_foreign_origin() {
        // The same check runs on the upgrade request, before any 101 or 426.
        assert_eq!(
            hdr("nova-a1b2c3.local", Some("http://evil.example:80")),
            Err(ApiError::OriginRejected)
        );
        // Inverted by the D9 amendment: an https origin on an allowed name is accepted.
        assert_eq!(
            hdr("nova-a1b2c3.local", Some("https://nova-a1b2c3.local")),
            Ok(())
        );
        assert_eq!(
            hdr("nova-a1b2c3.local", Some("http://nova-a1b2c3.local/")),
            Err(ApiError::OriginRejected)
        );
    }

    #[test]
    fn oversized_host_and_origin_are_refused() {
        let long = [b'a'; MAX_HOST + 1];
        assert_eq!(
            check_host_origin(&POLICY, Some(&long), None),
            Err(ApiError::OriginRejected)
        );
        let mut origin = [b'a'; MAX_ORIGIN + 1];
        origin[..7].copy_from_slice(b"http://");
        assert_eq!(
            check_host_origin(&POLICY, Some(b"nova-a1b2c3"), Some(&origin)),
            Err(ApiError::OriginRejected)
        );
    }

    #[test]
    fn malformed_ports_and_addresses_are_refused() {
        for h in [
            "nova-a1b2c3:",
            "nova-a1b2c3:99999",
            "nova-a1b2c3:8x",
            "192.168.01.50",
            "192.168.1",
            "192.168.1.50.1",
            "192.168.1.256",
            ":80",
        ] {
            assert_eq!(hdr(h, None), Err(ApiError::OriginRejected), "{h}");
        }
    }

    #[test]
    fn empty_hostname_never_matches() {
        let policy = HostPolicy {
            hostname: "",
            ipv4: &[],
            extra_host_names: &[],
        };
        for h in [&b""[..], b".local", b"x"] {
            assert!(check_host_origin(&policy, Some(h), None).is_err());
        }
    }

    // ---- m1-api-v1 2.4: names from the installer ----

    const NOVA: &str = "nova-a1b2c3";
    const IPV4: [Ipv4Addr; 1] = [Ipv4Addr::new(192, 168, 1, 50)];

    fn policy<'a>(extra: &'a [&'a str]) -> HostPolicy<'a> {
        HostPolicy {
            hostname: NOVA,
            ipv4: &IPV4,
            extra_host_names: extra,
        }
    }

    fn check(p: &HostPolicy, host: &str, origin: Option<&str>) -> Result<(), ApiError> {
        check_host_origin(p, Some(host.as_bytes()), origin.map(str::as_bytes))
    }

    #[test]
    fn scenario_installer_extra_host_name() {
        let p = policy(&["evse.example.org", "evse"]);
        assert_eq!(
            check(&p, "evse.example.org", Some("https://evse.example.org")),
            Ok(())
        );
        assert_eq!(check(&p, "EVSE", None), Ok(()));
    }

    /// No name is taken from the DHCP lease (owner decision 2026-12-10, design D9): the
    /// router's name for Nova works only once the installer stores it as an extra name.
    #[test]
    fn scenario_router_name_added_as_an_extra_host_name() {
        let before = policy(&[]);
        assert_eq!(
            check(&before, "nova-a1b2c3.lan", Some("http://nova-a1b2c3.lan")),
            Err(ApiError::OriginRejected)
        );
        let after = policy(&["nova-a1b2c3.lan"]);
        assert_eq!(
            check(&after, "nova-a1b2c3.lan", Some("http://nova-a1b2c3.lan")),
            Ok(())
        );
    }

    #[test]
    fn scenario_rebinding_through_a_configured_name_is_still_refused_for_other_names() {
        let p = policy(&["garage.example.org"]);
        for h in [
            "evil.lan",
            "nova-a1b2c3.lan",
            "nova-a1b2c3.example.org",
            "x.garage.example.org",
            "garage.example.org.evil.example",
            "example.org",
            "garage.example.org.",
            ".lan",
            "nova-a1b2c3.lan.evil.example",
            "a-nova-a1b2c3.lan",
        ] {
            assert_eq!(check(&p, h, None), Err(ApiError::OriginRejected), "{h}");
        }
    }

    #[test]
    fn scenario_origin_from_an_allowed_name_with_a_foreign_scheme() {
        for o in [
            "ftp://nova-a1b2c3.local",
            "ws://nova-a1b2c3.local",
            "file://nova-a1b2c3.local",
            "//nova-a1b2c3.local",
            "nova-a1b2c3.local",
            "HTTP2://nova-a1b2c3.local",
        ] {
            assert_eq!(
                hdr("nova-a1b2c3.local", Some(o)),
                Err(ApiError::OriginRejected),
                "{o}"
            );
        }
    }

    #[test]
    fn scenario_https_origin_from_another_site() {
        assert_eq!(
            hdr("nova-a1b2c3.local", Some("https://evil.example")),
            Err(ApiError::OriginRejected)
        );
    }

    #[test]
    fn scenario_longest_name_with_a_port() {
        let name = std::format!("{}.{}", "a".repeat(30), "b".repeat(33));
        assert_eq!(name.len(), 64);
        let extra = [name.as_str()];
        let p = policy(&extra);
        assert_eq!(check(&p, &name, None), Ok(()));
        let with_port = std::format!("{name}:8443");
        assert_eq!(with_port.len(), 69);
        assert_eq!(
            check(&p, &with_port, Some(&std::format!("https://{with_port}"))),
            Ok(())
        );
        let max_port = std::format!("{name}:65535");
        assert_eq!(max_port.len(), MAX_HOST);
        assert_eq!(check(&p, &max_port, None), Ok(()));
    }

    #[test]
    fn host_bounds() {
        // A 65-byte name is refused with and without a port, even when configured.
        let long = std::format!("{}.{}", "a".repeat(31), "b".repeat(33));
        assert_eq!(long.len(), 65);
        let extra = [long.as_str()];
        let p = policy(&extra);
        assert!(check(&p, &long, None).is_err());
        assert!(check(&p, &std::format!("{long}:80"), None).is_err());
        assert!(check(&p, &std::format!("https://{long}"), None).is_err());
        assert!(check(
            &p,
            "nova-a1b2c3.local",
            Some(&std::format!("http://{long}"))
        )
        .is_err());
        // A 71-byte raw Host is refused.
        let name64 = std::format!("{}.{}", "a".repeat(30), "b".repeat(33));
        let extra = [name64.as_str()];
        let p = policy(&extra);
        let raw71 = std::format!("{name64}:655350");
        assert_eq!(raw71.len(), 71);
        assert!(check(&p, &raw71, None).is_err());
        let padded = std::format!("{name64}:00080");
        assert_eq!(padded.len(), 70);
        assert_eq!(check(&p, &padded, None), Ok(()));
    }

    #[test]
    fn scenario_ipv6_literal() {
        let p = policy(&["evse"]);
        for h in [
            "[fe80::1]",
            "[fe80::1]:80",
            "[::1]",
            "[::ffff:192.168.1.50]:80",
        ] {
            assert_eq!(check(&p, h, None), Err(ApiError::OriginRejected), "{h}");
        }
    }

    #[test]
    fn a_configured_name_never_matches_an_empty_host() {
        let p = policy(&["evse"]);
        for h in ["", ":80", "."] {
            assert!(check(&p, h, None).is_err(), "{h:?}");
        }
    }

    use core::cell::Cell;

    use proptest::test_runner::{Config, TestRunner};

    const CASES: u32 = 10_000;

    /// One header value made from an enumerated name, then mutated: prefixes, suffixes,
    /// truncations, junk, case flips.
    fn mangle(
        names: &[std::string::String],
        pick: usize,
        mutation: u8,
        junk: &str,
        upper: u32,
    ) -> std::string::String {
        let base = names[pick % names.len()].clone();
        let mutated: std::string::String = match mutation {
            0 | 1 => base,
            2 => std::format!("{junk}{base}"),
            3 => std::format!("{base}{junk}"),
            4 => std::format!("{junk}.{base}"),
            5 => std::format!("{base}.{junk}"),
            6 => base.chars().skip(1).collect(),
            7 => base.chars().take(base.len().saturating_sub(1)).collect(),
            _ => std::string::String::from(junk),
        };
        mutated
            .chars()
            .enumerate()
            .map(|(i, c)| {
                if upper >> (i % 32) & 1 == 1 {
                    c.to_ascii_uppercase()
                } else {
                    c
                }
            })
            .collect()
    }

    /// `Ok` implies the port-stripped Host equals, ASCII case-insensitively, one of the
    /// enumerated names, and so does the Origin's authority, whose scheme is http or
    /// https: no suffix or prefix matching, whatever the policy and the headers. The
    /// Host and the Origin are picked and mutated independently.
    #[test]
    fn host_and_origin_match_only_enumerated_names() {
        let hosts = (
            0usize..8,
            prop_oneof![5 => Just(0u8), 4 => 1u8..9],
            "[a-zA-Z0-9.:\\[\\]-]{0,6}",
            any::<u32>(),
        );
        let ports = prop_oneof![Just(""), Just(":80"), Just(":65535"), Just(":x"), Just(":")];
        let policy_fields = (
            "[a-z0-9]{1,6}(-[a-z0-9]{1,4})?",
            proptest::collection::vec("[a-z0-9]{1,4}(\\.[a-z0-9]{1,4}){0,2}", 0..=4),
        );
        let origin_fields = (hosts.clone(), ports.clone(), 0u8..6);
        let strategy = (policy_fields, (hosts, ports), origin_fields);
        let (both, host_only) = (Cell::new(0u32), Cell::new(0u32));
        let mut runner = TestRunner::new(Config::with_cases(CASES));
        runner
            .run(
                &strategy,
                |((hostname, extra), (host_f, host_port), (origin_f, origin_port, scheme))| {
                    let ipv4 = [Ipv4Addr::new(10, 0, 0, 2)];
                    let extra_refs: std::vec::Vec<&str> =
                        extra.iter().map(std::string::String::as_str).collect();
                    let p = HostPolicy {
                        hostname: &hostname,
                        ipv4: &ipv4,
                        extra_host_names: &extra_refs,
                    };
                    let mut names = std::vec![
                        std::string::String::from("10.0.0.2"),
                        hostname.clone(),
                        std::format!("{hostname}.local"),
                    ];
                    names.extend(extra.iter().cloned());

                    let host = std::format!(
                        "{}{host_port}",
                        mangle(&names, host_f.0, host_f.1, &host_f.2, host_f.3)
                    );
                    let origin_authority = std::format!(
                        "{}{origin_port}",
                        mangle(&names, origin_f.0, origin_f.1, &origin_f.2, origin_f.3)
                    );
                    let origin = match scheme {
                        0 => None,
                        1 | 2 => Some(std::format!("http://{origin_authority}")),
                        3 => Some(std::format!("https://{origin_authority}")),
                        4 => Some(std::format!("ftp://{origin_authority}")),
                        _ => Some(std::string::String::from("null")),
                    };
                    let ok = check_host_origin(
                        &p,
                        Some(host.as_bytes()),
                        origin.as_deref().map(str::as_bytes),
                    )
                    .is_ok();
                    if !ok {
                        return Ok(());
                    }
                    let in_names = |authority: &str| {
                        let stripped = authority.rsplit_once(':').map_or(authority, |(h, _)| h);
                        names.iter().any(|n| n.eq_ignore_ascii_case(stripped))
                    };
                    prop_assert!(in_names(&host), "Host {host} accepted, not in {names:?}");
                    match &origin {
                        None => host_only.set(host_only.get() + 1),
                        Some(o) => {
                            let authority = o
                                .strip_prefix("http://")
                                .or_else(|| o.strip_prefix("https://"));
                            prop_assert!(authority.is_some(), "scheme of {o}");
                            let authority = authority.unwrap_or_default();
                            prop_assert!(
                                in_names(authority),
                                "Origin {o} accepted, not in {names:?}"
                            );
                            both.set(both.get() + 1);
                        }
                    }
                    Ok(())
                },
            )
            .unwrap();
        let (both, host_only) = (both.get(), host_only.get());
        assert!(
            host_only >= 100,
            "only {host_only} hosts accepted without an Origin"
        );
        assert!(both >= 100, "only {both} Host and Origin pairs accepted");
    }

    #[test]
    fn scenario_look_alike_media_type() {
        for ct in [
            "text/plain; application/json",
            "application/json; charset=latin1",
            "application/jsonp",
            "application/json;",
            "application/json; charset=utf-8; x=1",
            "application/json; boundary=x",
            "text/plain",
            "",
        ] {
            assert_eq!(
                check_content_type(Some(ct.as_bytes())),
                Err(ApiError::UnsupportedMediaType),
                "{ct}"
            );
        }
        assert_eq!(
            check_content_type(None),
            Err(ApiError::UnsupportedMediaType)
        );
    }

    #[test]
    fn exact_json_media_type_is_accepted() {
        for ct in [
            "application/json",
            "Application/JSON",
            "application/json; charset=utf-8",
            "application/json;charset=UTF-8",
            " application/json ",
        ] {
            assert_eq!(check_content_type(Some(ct.as_bytes())), Ok(()), "{ct}");
        }
    }

    #[test]
    fn scenario_oversized_body() {
        assert_eq!(check_body_len(1024), Ok(()));
        assert_eq!(check_body_len(1025), Err(ApiError::BodyTooLarge));
        assert_eq!(check_body_len(2000), Err(ApiError::BodyTooLarge));
    }

    #[test]
    fn long_authorization_is_unauthorized() {
        assert_eq!(check_authorization_len(Some(&[b'a'; 80])), Ok(()));
        assert_eq!(
            check_authorization_len(Some(&[b'a'; 81])),
            Err(ApiError::Unauthorized)
        );
    }
}
