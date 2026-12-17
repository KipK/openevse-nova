//! The provisioning access point's captive answers (OpenSpec change `m1-setup-network`, design
//! D1 to D3): the wildcard DNS reply and the body-free redirect for a foreign Host. Pure and
//! total over arbitrary bytes; nothing here touches a socket.
//!
//! Nothing here is ever used on the station interface (I1, I6): [`classify`] returns `None` for
//! it, and the firmware binds no DNS socket on the station stack.

use core::time::Duration;

use crate::guard::{self, HostPolicy, AP_ADDRESS};
use crate::ws::Interface;

/// The classic DNS datagram bound: a longer query is dropped, and no answer is longer (I5).
pub const DNS_MAX: usize = 512;
/// Short on purpose: the phone asks again once it leaves the access point.
const DNS_TTL: Duration = Duration::from_secs(10);

/// The DNS answer to one query datagram, written into `out`, or `None` when nothing is sent.
///
/// Every A/IN question gets [`AP_ADDRESS`] (design D1, wildcard); any other type gets NOERROR
/// with no answer; a non-query opcode gets NOTIMP; a datagram that does not parse, a query over
/// [`DNS_MAX`] bytes, or one whose answer would not fit gets nothing. A datagram that is itself
/// a response (QR set) gets nothing either, so two such servers can never answer each other.
/// A query with a question count other than 1 gets nothing: no resolver sends 0 or 2 and more,
/// and each extra question would echo and answer once more, which would amplify a spoofed one.
pub fn dns_reply(query: &[u8], out: &mut [u8]) -> Option<usize> {
    const QR: u8 = 0x80;
    let qdcount = u16::from_be_bytes([*query.get(4)?, *query.get(5)?]);
    if query.len() > DNS_MAX || query.get(2)? & QR != 0 || qdcount != 1 {
        return None;
    }
    let out_len = out.len().min(DNS_MAX);
    let out = out.get_mut(..out_len)?;
    let len = edge_captive::reply(query, &AP_ADDRESS.octets(), DNS_TTL, out).ok()?;
    (len <= out_len).then_some(len)
}

/// What the access point sends for a request under a foreign Host: a 302 whose only body is
/// none, so no byte of Nova data leaves with it (I2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptiveAnswer {
    /// A connectivity probe: to the setup page with the portal marker (design D3).
    Portal,
    /// Any other path: to the setup page.
    Root,
}

const PORTAL_REDIRECT: &[u8] = b"HTTP/1.1 302 Found\r\n\
Location: http://192.168.4.1/?portal\r\n\
Cache-Control: no-store\r\n\
Connection: close\r\n\
Content-Length: 0\r\n\r\n";

const ROOT_REDIRECT: &[u8] = b"HTTP/1.1 302 Found\r\n\
Location: http://192.168.4.1/\r\n\
Cache-Control: no-store\r\n\
Connection: close\r\n\
Content-Length: 0\r\n\r\n";

impl CaptiveAnswer {
    /// The `Location` of the answer, for a server that writes the head through its own response
    /// type (picoserve): the other headers are always `Cache-Control: no-store`, `Connection:
    /// close` and `Content-Length: 0`, as in [`CaptiveAnswer::bytes`] (a test keeps them equal).
    pub const fn location(self) -> &'static str {
        match self {
            Self::Portal => "http://192.168.4.1/?portal",
            Self::Root => "http://192.168.4.1/",
        }
    }

    /// The whole response, head and (empty) body, to write as is and then close.
    pub const fn bytes(self) -> &'static [u8] {
        match self {
            Self::Portal => PORTAL_REDIRECT,
            Self::Root => ROOT_REDIRECT,
        }
    }
}

/// The connectivity-probe paths of the phone and laptop vendors (spec `http-server`).
const PROBE_PATHS: [&[u8]; 6] = [
    b"/generate_204",
    b"/gen_204",
    b"/hotspot-detect.html",
    b"/library/test/success.html",
    b"/connecttest.txt",
    b"/ncsi.txt",
];

/// The captive answer for a request, or `None` when the normal pipeline (the guard's 403
/// included) decides. `policy` is the allow-list of the interface the request came through
/// ([`HostPolicy::for_interface`]).
///
/// The answer needs all of: the access point; GET or HEAD; a Host that is present, within the
/// guard's bound and not allowed; a path outside `/api/` and `/debug/` (design D3). `path` is the
/// request target, query included.
pub fn classify(
    interface: Interface,
    policy: &HostPolicy,
    method: &[u8],
    host: Option<&[u8]>,
    path: &[u8],
) -> Option<CaptiveAnswer> {
    if interface != Interface::AccessPoint || !matches!(method, b"GET" | b"HEAD") {
        return None;
    }
    let host = host.filter(|h| h.len() <= guard::MAX_HOST)?;
    if guard::host_allowed(policy, host) {
        return None;
    }
    let route = path.split(|&b| b == b'?').next().unwrap_or_default();
    if route.starts_with(b"/api/") || route.starts_with(b"/debug/") {
        return None;
    }
    Some(if PROBE_PATHS.contains(&route) {
        CaptiveAnswer::Portal
    } else {
        CaptiveAnswer::Root
    })
}

#[cfg(test)]
mod tests;
