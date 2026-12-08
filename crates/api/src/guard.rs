//! Cross-origin and size guards over borrowed request metadata (design D8, D9).
//! Pure functions: no server types, no allocation, total over arbitrary bytes.

use core::net::Ipv4Addr;

use crate::error::ApiError;

/// Largest accepted request body.
pub const MAX_BODY: usize = 1024;
/// Largest accepted request path (including any query).
pub const MAX_PATH: usize = 64;
pub const MAX_HOST: usize = 64;
pub const MAX_ORIGIN: usize = 128;
pub const MAX_AUTHORIZATION: usize = 80;

/// The names this device answers to, supplied by the firmware per request.
#[derive(Debug, Clone, Copy)]
pub struct HostPolicy<'a> {
    /// Lowercase hostname without the `.local` suffix; empty disables the name match.
    pub hostname: &'a str,
    /// Current IPv4 addresses of the device.
    pub ipv4: &'a [Ipv4Addr],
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

/// `http://` plus an allowed host, any port. `null`, other schemes and any path are refused.
fn origin_allowed(policy: &HostPolicy, origin: &[u8]) -> bool {
    origin
        .strip_prefix(b"http://")
        .is_some_and(|authority| host_allowed(policy, authority))
}

/// Compared case-insensitively, port stripped. A trailing dot never matches.
fn host_allowed(policy: &HostPolicy, authority: &[u8]) -> bool {
    let Some(host) = strip_port(authority) else {
        return false;
    };
    if let Some(ip) = parse_ipv4(host) {
        return policy.ipv4.contains(&ip);
    }
    let name = policy.hostname.as_bytes();
    if name.is_empty() {
        return false;
    }
    let (stem, suffix) = host.split_at(host.len().saturating_sub(b".local".len()));
    host.eq_ignore_ascii_case(name)
        || (suffix.eq_ignore_ascii_case(b".local") && stem.eq_ignore_ascii_case(name))
}

/// Drops a `:port` (1 to 5 digits, at most 65535). `None` for a malformed port.
fn strip_port(authority: &[u8]) -> Option<&[u8]> {
    let Some(colon) = authority.iter().rposition(|&b| b == b':') else {
        return Some(authority);
    };
    let (host, port) = (&authority[..colon], &authority[colon + 1..]);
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
    use super::*;

    const POLICY: HostPolicy = HostPolicy {
        hostname: "nova-a1b2c3",
        ipv4: &[Ipv4Addr::new(192, 168, 1, 50)],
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
        assert_eq!(
            hdr("nova-a1b2c3.local", Some("https://nova-a1b2c3.local")),
            Err(ApiError::OriginRejected)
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
        };
        for h in [&b""[..], b".local", b"x"] {
            assert!(check_host_origin(&policy, Some(h), None).is_err());
        }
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
