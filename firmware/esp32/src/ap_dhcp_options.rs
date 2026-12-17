// The access point's DHCP server options (change `m1-setup-network`, task 3.1, design D1, R10), in
// ONE source file: `ap_dhcp` uses it as a module and the host test `crates/api/tests/ap_dhcp_options.rs`
// `include!`s it (as `ui_pack.rs`), so the test checks the options the firmware serves. Items only,
// no `use`: every path is spelled out. Needs `edge-dhcp` (`server`, no `io`) on both sides.

/// A lease lasts 10 minutes, so a client that left frees its address soon (`ap_dhcp` module doc).
pub const LEASE_SECS: u32 = 600;

/// What a phone that joined the access point is told: the access point is its router and its
/// only DNS server, so every name it looks up reaches the wildcard answers of
/// `api::captive::dns_reply` (a phone with no DNS server never asks, and never raises its portal
/// window). `gateway` and `dns` hold the one address each for the borrow.
pub fn server_options<'a>(
    address: core::net::Ipv4Addr,
    gateway: &'a mut [core::net::Ipv4Addr; 1],
    dns: &'a [core::net::Ipv4Addr; 1],
) -> edge_dhcp::server::ServerOptions<'a> {
    let mut options = edge_dhcp::server::ServerOptions::new(address, Some(gateway));
    options.dns = dns.as_slice();
    options.lease_duration_secs = LEASE_SECS;
    options
}
