//! Cross-origin and size guards over borrowed request metadata (design D8, D9).
//! Pure functions: no server types, no allocation, total over arbitrary bytes.

use core::net::Ipv4Addr;

use heapless::String;

use crate::error::ApiError;

/// Largest accepted request body.
pub const MAX_BODY: usize = 1024;
/// Largest accepted request path (including any query).
pub const MAX_PATH: usize = 64;
/// Raw Host header: a 64 B name, `:` and a port of up to 5 digits (design D8).
pub const MAX_HOST: usize = 70;
/// A host name after the port is stripped (design D8).
pub const MAX_HOST_NAME: usize = 64;
pub const MAX_ORIGIN: usize = 128;
pub const MAX_AUTHORIZATION: usize = 80;

/// The names this device answers to, supplied by the firmware per request.
///
/// Every name in it must have been checked: the DHCP domain comes only from
/// [`accept_dhcp_domain`] (a [`DhcpDomain`] cannot be built otherwise), and the extra host
/// names only from a decoded system record (`config::decode_system`, which validates them
/// with `config::is_valid_host_name`) or from `config::validate_system`. A name from any
/// other source could widen the Host and Origin allow-list (design D9).
#[derive(Debug, Clone, Copy)]
pub struct HostPolicy<'a> {
    /// Lowercase hostname without the `.local` suffix; empty disables the name match.
    pub hostname: &'a str,
    /// Current IPv4 addresses of the device.
    pub ipv4: &'a [Ipv4Addr],
    /// Domain of the current station lease, from [`accept_dhcp_domain`]; `None` in
    /// access-point-only mode and while the lease supplies none (design D9).
    pub dhcp_domain: Option<&'a DhcpDomain>,
    /// The installer's extra host names, from the decoded system record at boot.
    pub extra_host_names: &'a [&'a str],
}

/// A DHCP domain that passed [`accept_dhcp_domain`]: the only way to make one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DhcpDomain(String<62>);

impl DhcpDomain {
    pub fn as_str(&self) -> &str {
        &self.0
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
fn host_allowed(policy: &HostPolicy, authority: &[u8]) -> bool {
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
    let own = !name.is_empty()
        && (joined_eq(host, name, None)
            || joined_eq(host, name, Some("local"))
            || policy
                .dhcp_domain
                .is_some_and(|d| joined_eq(host, name, Some(d.as_str()))));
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

/// Single-label DHCP domains that are no delegated top-level domain (design D9).
const SINGLE_LABEL_DOMAINS: [&str; 5] = ["lan", "home", "internal", "localdomain", "corp"];

const DHCP_OPTION_DOMAIN: u8 = 15;
const DHCP_OPTION_OVERLOAD: u8 = 52;

/// The DHCP domain to use for `<hostname>.<domain>`, from the whole options area of a
/// station ACK (the bytes after the magic cookie), or `None`. Total over arbitrary bytes.
///
/// Ignored when option 15 appears more than once or option 52 is present (a split
/// encoding could otherwise be read as a different name), when the options are truncated,
/// or when the domain is not acceptable (design D9): trailing NULs stripped, lowercased,
/// a valid host name, `hostname.domain` within 64 bytes, and a single label only from a
/// fixed list. The firmware stores the result and lends it to [`HostPolicy`].
pub fn accept_dhcp_domain(hostname: &str, options: &[u8]) -> Option<DhcpDomain> {
    let mut domain: Option<&[u8]> = None;
    let mut rest = options;
    while let [code, tail @ ..] = rest {
        match *code {
            0 => rest = tail,
            255 => break,
            code => {
                let (&len, tail) = tail.split_first()?;
                let (value, after) = tail.split_at_checked(usize::from(len))?;
                rest = after;
                if code == DHCP_OPTION_OVERLOAD || (code == DHCP_OPTION_DOMAIN && domain.is_some())
                {
                    return None;
                }
                if code == DHCP_OPTION_DOMAIN {
                    domain = Some(value);
                }
            }
        }
    }
    let mut value = domain?;
    while let [head @ .., 0] = value {
        value = head;
    }
    if !value.is_ascii() {
        return None;
    }
    let mut out: String<62> = String::new();
    for &b in value {
        out.push(char::from(b.to_ascii_lowercase())).ok()?;
    }
    let acceptable = !hostname.is_empty()
        && hostname.len().saturating_add(1).saturating_add(out.len()) <= MAX_HOST_NAME
        && config::is_valid_host_name(&out)
        && (out.contains('.') || SINGLE_LABEL_DOMAINS.contains(&out.as_str()));
    acceptable.then_some(DhcpDomain(out))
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
        dhcp_domain: None,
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
            dhcp_domain: dd("lan"),
            extra_host_names: &[],
        };
        for h in [&b""[..], b".local", b"x"] {
            assert!(check_host_origin(&policy, Some(h), None).is_err());
        }
    }

    // ---- m1-api-v1 2.4: names from the DHCP lease and the installer ----

    const NOVA: &str = "nova-a1b2c3";
    const IPV4: [Ipv4Addr; 1] = [Ipv4Addr::new(192, 168, 1, 50)];

    fn policy<'a>(dhcp: Option<&'a DhcpDomain>, extra: &'a [&'a str]) -> HostPolicy<'a> {
        HostPolicy {
            hostname: NOVA,
            ipv4: &IPV4,
            dhcp_domain: dhcp,
            extra_host_names: extra,
        }
    }

    /// An accepted DHCP domain (leaked: the policy borrows it, and tests are short-lived).
    fn dd(domain: &str) -> Option<&'static DhcpDomain> {
        accept_dhcp_domain(NOVA, &options(domain.as_bytes()))
            .map(|d| &*std::boxed::Box::leak(std::boxed::Box::new(d)))
    }

    fn check(p: &HostPolicy, host: &str, origin: Option<&str>) -> Result<(), ApiError> {
        check_host_origin(p, Some(host.as_bytes()), origin.map(str::as_bytes))
    }

    /// An options area as a router sends it: other options around option 15.
    fn options(domain: &[u8]) -> std::vec::Vec<u8> {
        let mut o = std::vec![53, 1, 5, 1, 4, 255, 255, 255, 0, 0];
        o.extend([15, domain.len() as u8]);
        o.extend(domain);
        o.extend([6, 4, 192, 168, 1, 1, 255]);
        o
    }

    fn domain(raw: &[u8]) -> Option<std::string::String> {
        accept_dhcp_domain(NOVA, &options(raw)).map(|d| d.as_str().into())
    }

    #[test]
    fn scenario_name_from_the_routers_dhcp_domain() {
        assert_eq!(domain(b"Lan").as_deref(), Some("lan"));
        let p = policy(dd("lan"), &[]);
        assert_eq!(
            check(&p, "nova-a1b2c3.lan", Some("http://nova-a1b2c3.lan")),
            Ok(())
        );
        assert_eq!(check(&p, "NOVA-A1B2C3.LAN", None), Ok(()));
    }

    #[test]
    fn scenario_event_stream_through_the_routers_name() {
        assert_eq!(domain(b"fritz.box").as_deref(), Some("fritz.box"));
        let p = policy(dd("fritz.box"), &[]);
        assert_eq!(
            check(
                &p,
                "nova-a1b2c3.fritz.box",
                Some("http://nova-a1b2c3.fritz.box:80")
            ),
            Ok(())
        );
    }

    #[test]
    fn scenario_dhcp_domain_changes() {
        let lan = policy(dd("lan"), &[]);
        let home = policy(dd("home"), &[]);
        assert_eq!(check(&lan, "nova-a1b2c3.lan", None), Ok(()));
        assert!(check(&home, "nova-a1b2c3.lan", None).is_err());
        assert_eq!(check(&home, "nova-a1b2c3.home", None), Ok(()));
    }

    #[test]
    fn scenario_dhcp_lease_lost() {
        let gone = policy(None, &[]);
        assert!(check(&gone, "nova-a1b2c3.lan", None).is_err());
        assert_eq!(check(&gone, "nova-a1b2c3.local", None), Ok(()));
    }

    #[test]
    fn scenario_provisioning_access_point_only() {
        let p = policy(None, &[]);
        assert_eq!(check(&p, "nova-a1b2c3.local", None), Ok(()));
        assert_eq!(check(&p, "192.168.1.50", None), Ok(()));
        assert!(check(&p, "nova-a1b2c3.lan", None).is_err());
    }

    #[test]
    fn scenario_renewal_without_a_domain() {
        // An ACK with other options but no option 15.
        let ack = [53, 1, 5, 1, 4, 255, 255, 255, 0, 255];
        assert_eq!(accept_dhcp_domain(NOVA, &ack), None);
        assert_eq!(accept_dhcp_domain(NOVA, &[]), None);
        assert!(check(&policy(None, &[]), "nova-a1b2c3.lan", None).is_err());
    }

    #[test]
    fn scenario_public_top_level_domain_from_dhcp() {
        for d in ["com", "box", "io", "net", "local", "arpa"] {
            assert_eq!(domain(d.as_bytes()), None, "{d}");
        }
        // With no accepted domain a request under it is refused.
        assert!(check(&policy(None, &[]), "nova-a1b2c3.com", None).is_err());
    }

    #[test]
    fn each_single_label_of_the_list_is_accepted() {
        for d in ["lan", "home", "internal", "localdomain", "corp"] {
            assert_eq!(domain(d.as_bytes()).as_deref(), Some(d), "{d}");
        }
    }

    #[test]
    fn scenario_invalid_dhcp_domain() {
        let long = "a".repeat(62);
        let mut cases: std::vec::Vec<&[u8]> = std::vec![
            b"caf\xc3\xa9.lan",
            b"a..lan",
            b".lan",
            b"-a.lan",
            b"a-.lan",
            b"a_b.lan",
            b"a b.lan",
            b"123",
            b"192.168.1.1",
            b"",
            b"\0\0",
        ];
        cases.push(long.as_bytes());
        for c in cases {
            assert_eq!(domain(c), None, "{c:?}");
        }
        // hostname + '.' + domain over 64 bytes: 11 + 1 + 53 = 65 refused, 52 accepted.
        let d53 = std::format!("{}.{}", "a".repeat(26), "b".repeat(26));
        assert_eq!(d53.len(), 53);
        assert_eq!(domain(d53.as_bytes()), None);
        let d52 = &d53[..52];
        assert_eq!(domain(d52.as_bytes()).as_deref(), Some(d52));
        // A name that cannot fit also needs a hostname to measure against.
        assert_eq!(accept_dhcp_domain("", &options(b"lan")), None);
    }

    #[test]
    fn scenario_nul_terminated_dhcp_domain() {
        assert_eq!(domain(b"lan\0").as_deref(), Some("lan"));
        assert_eq!(domain(b"lan\0\0\0").as_deref(), Some("lan"));
        assert_eq!(domain(b"la\0n"), None, "an inner NUL is no label byte");
    }

    #[test]
    fn scenario_dhcp_domain_with_a_trailing_dot() {
        assert_eq!(domain(b"lan."), None);
        assert_eq!(domain(b"lan.\0"), None);
    }

    #[test]
    fn scenario_loopback_or_mdns_dhcp_domain() {
        for d in ["localhost", "x.local", "local", "a.b.localhost", "LOCAL"] {
            assert_eq!(domain(d.as_bytes()), None, "{d}");
        }
    }

    #[test]
    fn scenario_reserved_home_domain() {
        assert_eq!(domain(b"home.arpa").as_deref(), Some("home.arpa"));
        let p = policy(dd("home.arpa"), &[]);
        assert_eq!(check(&p, "nova-a1b2c3.home.arpa", None), Ok(()));
    }

    #[test]
    fn scenario_split_or_overloaded_domain_option() {
        let mut twice = std::vec![15, 2, b'a', b'.', 15, 3, b'c', b'o', b'm'];
        assert_eq!(accept_dhcp_domain(NOVA, &twice), None);
        twice.truncate(4);
        twice.push(255);
        assert_eq!(accept_dhcp_domain(NOVA, &twice), None, "truncated value");
        let mut overload = options(b"lan");
        overload.splice(0..0, [52, 1, 3]);
        assert_eq!(accept_dhcp_domain(NOVA, &overload), None);
        // Even when option 52 comes after the domain.
        let mut late = options(b"lan");
        late.pop();
        late.extend([52, 1, 1, 255]);
        assert_eq!(accept_dhcp_domain(NOVA, &late), None);
        // Nothing after the end option counts.
        let mut after_end = options(b"lan");
        after_end.extend([52, 1, 1]);
        assert_eq!(domain(b"lan").as_deref(), Some("lan"));
        assert_eq!(
            accept_dhcp_domain(NOVA, &after_end)
                .as_ref()
                .map(DhcpDomain::as_str),
            Some("lan")
        );
        // Truncated option header or value: ignored, never a panic.
        for bad in [&[15u8][..], &[15, 5, b'l', b'a'], &[7]] {
            assert_eq!(accept_dhcp_domain(NOVA, bad), None);
        }
    }

    #[test]
    fn scenario_installer_extra_host_name() {
        let p = policy(None, &["evse.example.org", "evse"]);
        assert_eq!(
            check(&p, "evse.example.org", Some("https://evse.example.org")),
            Ok(())
        );
        assert_eq!(check(&p, "EVSE", None), Ok(()));
    }

    #[test]
    fn scenario_rebinding_through_a_configured_name_is_still_refused_for_other_names() {
        let p = policy(dd("lan"), &["garage.example.org"]);
        for h in [
            "evil.lan",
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
        let p = policy(None, &extra);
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
        let p = policy(None, &extra);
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
        let p = policy(None, &extra);
        let raw71 = std::format!("{name64}:655350");
        assert_eq!(raw71.len(), 71);
        assert!(check(&p, &raw71, None).is_err());
        let padded = std::format!("{name64}:00080");
        assert_eq!(padded.len(), 70);
        assert_eq!(check(&p, &padded, None), Ok(()));
    }

    #[test]
    fn scenario_ipv6_literal() {
        let p = policy(dd("lan"), &["evse"]);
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
        let p = policy(None, &["evse"]);
        for h in ["", ":80", "."] {
            assert!(check(&p, h, None).is_err(), "{h:?}");
        }
    }

    use core::cell::Cell;

    use proptest::test_runner::{Config, TestRunner};

    const CASES: u32 = 10_000;

    /// Whatever the options area, no panic; an accepted domain is a name of at most 62
    /// bytes of lowercase LDH labels that fits behind the hostname.
    #[test]
    fn arbitrary_options_areas() {
        let options = prop_oneof![
            proptest::collection::vec(any::<u8>(), 0..64),
            // Option 15 with a plausible value, amid noise.
            ("[A-Za-z0-9.-]{0,40}", 0u8..=3, any::<bool>()).prop_map(|(d, nuls, extra)| {
                let mut v = std::vec![53, 1, 5, 15, (d.len() + usize::from(nuls)) as u8];
                v.extend(d.bytes());
                v.extend(core::iter::repeat_n(0u8, usize::from(nuls)));
                if extra {
                    v.extend([15, 1, b'x']);
                }
                v.push(255);
                v
            }),
        ];
        let accepted = Cell::new(0u32);
        let mut runner = TestRunner::new(Config::with_cases(CASES));
        runner
            .run(&(options, "[a-z0-9-]{0,32}"), |(options, hostname)| {
                if let Some(d) = accept_dhcp_domain(&hostname, &options) {
                    accepted.set(accepted.get() + 1);
                    let d = d.as_str();
                    prop_assert!(!d.is_empty() && d.len() <= 62);
                    prop_assert!(hostname.len() + 1 + d.len() <= 64);
                    let lowercase_ldh = d.split('.').all(|l| {
                        (1..=63).contains(&l.len())
                            && l.bytes()
                                .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase() || b == b'-')
                            && !l.starts_with('-')
                            && !l.ends_with('-')
                    });
                    prop_assert!(lowercase_ldh);
                    prop_assert!(d.contains('.') || SINGLE_LABEL_DOMAINS.contains(&d));
                }
                Ok(())
            })
            .unwrap();
        let accepted = accepted.get();
        assert!(accepted >= 100, "only {accepted} domains accepted");
        assert!(accepted < CASES, "the refusing side is exercised too");
    }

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
            proptest::option::of(prop_oneof![
                Just(std::string::String::from("lan")),
                Just(std::string::String::from("fritz.box")),
                "[a-z]{1,3}(\\.[a-z]{1,3}){0,2}",
            ]),
            proptest::collection::vec("[a-z0-9]{1,4}(\\.[a-z0-9]{1,4}){0,2}", 0..=4),
        );
        let origin_fields = (hosts.clone(), ports.clone(), 0u8..6);
        let strategy = (policy_fields, (hosts, ports), origin_fields);
        let (both, host_only) = (Cell::new(0u32), Cell::new(0u32));
        let mut runner = TestRunner::new(Config::with_cases(CASES));
        runner
            .run(
                &strategy,
                |(
                    (hostname, dhcp, extra),
                    (host_f, host_port),
                    (origin_f, origin_port, scheme),
                )| {
                    let ipv4 = [Ipv4Addr::new(10, 0, 0, 2)];
                    let domain = dhcp.as_deref().and_then(|s| dd(s));
                    let extra_refs: std::vec::Vec<&str> =
                        extra.iter().map(std::string::String::as_str).collect();
                    let p = HostPolicy {
                        hostname: &hostname,
                        ipv4: &ipv4,
                        dhcp_domain: domain,
                        extra_host_names: &extra_refs,
                    };
                    let mut names = std::vec![
                        std::string::String::from("10.0.0.2"),
                        hostname.clone(),
                        std::format!("{hostname}.local"),
                    ];
                    if let Some(d) = domain {
                        names.push(std::format!("{hostname}.{}", d.as_str()));
                    }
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
