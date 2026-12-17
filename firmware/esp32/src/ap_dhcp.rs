//! The provisioning access point's DHCP server (change `m1-firmware-integration`, task 5.1,
//! design D10, D11): without it a phone that joined the access point gets no address and cannot
//! reach the HTTP server. `edge-dhcp` (no_std, no alloc, MIT OR Apache-2.0, the family of the
//! `edge-mdns` responder) runs over `edge-nal-embassy`'s UDP socket on the access point's stack.
//!
//! Leases: 4 addresses (`.2` to `.5`), the same number as the radio's cap of 4 associated clients
//! (`config::wifi::AP_MAX_CLIENTS`), so a client that is associated can always get one; the table is 4
//! entries and a lease lasts 10 minutes, so a client that left frees its address soon (the server
//! hands out an expired lease's address once the range is used up). The router and the only DNS
//! server it announces are the access point itself (`ap_dhcp_options`, host-tested).
//!
//! Captive DNS (change `m1-setup-network`, task 3.1, design D1, D2): the same task runs a second loop,
//! beside the DHCP server in a `select`, that answers every DNS query on UDP port 53 with the access
//! point's own address (`api::captive::dns_reply`, TTL 10 s, host-tested for any input). It is bound
//! on the access point's stack only: the station stack has no port 53 socket at all (I6). A phone
//! that joined the access point then resolves its connectivity-probe host to Nova, which answers it
//! with the portal redirect (`http.rs`).
//!
//! The server listens from boot: the stack has its static address from the start and the socket
//! needs no link. No Wi-Fi event subscription and no wait on `Stack::wait_config_up`.
//!
//! Memory: the DHCP socket is static, one UDP socket with a 768 B buffer each way (a DHCP message is
//! at most 576 B, the minimum every client must accept). The DNS side is a heap box made at boot
//! ([`DnsState`], about 2.1 KB: the socket's two 512 B buffers and the query and reply buffers), so
//! it takes nothing from the core-0 stack margin and the task's static future stays small (design
//! D8, F32).

use core::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

use alloc::boxed::Box;
use edge_dhcp::io::{self, DEFAULT_SERVER_PORT};
use edge_dhcp::server::Server;
use edge_nal::{UdpBind, UdpReceive, UdpSend};
use edge_nal_embassy::{Udp, UdpBuffers};
use embassy_futures::select::{Either, select};
use embassy_net::Stack;
use embassy_time::{Duration, Timer};
use log::{info, warn};
use static_cell::StaticCell;

use crate::ap_dhcp_options::server_options;
use crate::net::AP_ADDRESS;

/// At most this many leases: the radio's client cap (`config::wifi::AP_MAX_CLIENTS`).
const LEASES: usize = 4;
const BUF_BYTES: usize = 768;
/// The classic DNS datagram: the socket's buffers and the working buffers hold exactly one.
const DNS_BYTES: usize = api::captive::DNS_MAX;
const DNS_PORT: u16 = 53;
/// Pause before starting again after a server stopped on an error.
const RESTART_PAUSE: Duration = Duration::from_secs(5);

static UDP_BUFFERS: StaticCell<UdpBuffers<1, BUF_BYTES, BUF_BYTES, 2>> = StaticCell::new();

/// What the DNS loop owns, in one heap box made at boot ([`dns_state`]): the socket's buffers (one
/// socket, two datagram slots each way) and the buffers a query is read into and its answer written
/// from. Not in the task's future: that is a static of the core-0 stack margin (design D8).
pub struct DnsState {
    socket: UdpBuffers<1, DNS_BYTES, DNS_BYTES, 2>,
    query: [u8; DNS_BYTES],
    reply: [u8; DNS_BYTES],
}

/// The DNS loop's state, boxed and leaked for good. Call once at boot, before the tasks start: the
/// heap holds 97 KB then (design F19), and a failed allocation here ends in the allocation error
/// handler, which resets the unit before any link is up, like a failed task spawn.
pub fn dns_state() -> &'static mut DnsState {
    Box::leak(Box::new(DnsState {
        socket: UdpBuffers::new(),
        query: [0; DNS_BYTES],
        reply: [0; DNS_BYTES],
    }))
}

#[embassy_executor::task]
pub async fn ap_dhcp_task(stack: Stack<'static>, dns: &'static mut DnsState) -> ! {
    match select(dhcp_loop(stack), dns_loop(stack, dns)).await {
        Either::First(never) | Either::Second(never) => never,
    }
}

async fn dhcp_loop(stack: Stack<'static>) -> ! {
    let udp = Udp::new(stack, UDP_BUFFERS.init(UdpBuffers::new()));
    let mut server = Server::<_, LEASES>::new_with_et(AP_ADDRESS);
    let [a, b, c, _] = AP_ADDRESS.octets();
    server.range_start = Ipv4Addr::new(a, b, c, 2);
    server.range_end = Ipv4Addr::new(a, b, c, 1 + LEASES as u8);
    let mut gateway = [AP_ADDRESS; 1];
    let dns = [AP_ADDRESS; 1];
    let options = server_options(AP_ADDRESS, &mut gateway, &dns);
    let mut buf = [0u8; BUF_BYTES];
    info!(
        "ap_dhcp: serving {}-{} ({} leases)",
        server.range_start, server.range_end, LEASES
    );
    loop {
        let local = SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::UNSPECIFIED,
            DEFAULT_SERVER_PORT,
        ));
        match udp.bind(local).await {
            Ok(mut socket) => {
                // `run` only ends on an error; the pause keeps a persistent one from spinning.
                let result = io::server::run(&mut server, &options, &mut socket, &mut buf).await;
                warn!("ap_dhcp: stopped: {:?}", result);
            }
            Err(e) => warn!("ap_dhcp: bind failed: {:?}", e),
        }
        Timer::after(RESTART_PAUSE).await;
    }
}

async fn dns_loop(stack: Stack<'static>, state: &'static mut DnsState) -> ! {
    let DnsState {
        socket: buffers,
        query,
        reply,
    } = state;
    let udp = Udp::new(stack, &*buffers);
    info!("ap_dhcp: answering DNS with {}", AP_ADDRESS);
    loop {
        let local = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, DNS_PORT));
        match udp.bind(local).await {
            Ok(mut socket) => {
                let error = answer_queries(&mut socket, query, reply).await;
                warn!("ap_dhcp: DNS stopped: {:?}", error);
            }
            Err(e) => warn!("ap_dhcp: DNS bind failed: {:?}", e),
        }
        Timer::after(RESTART_PAUSE).await;
    }
}

/// Answer queries until the socket fails. A query that gets no answer (it does not parse, it is a
/// response, it is over 512 B) is dropped silently: a phone sends several a minute, and a log line
/// each would drown the console. A failed send drops that answer only; the phone asks again.
async fn answer_queries<S: UdpReceive + UdpSend>(
    socket: &mut S,
    query: &mut [u8; DNS_BYTES],
    reply: &mut [u8; DNS_BYTES],
) -> S::Error {
    loop {
        let (len, from) = match socket.receive(query).await {
            Ok(received) => received,
            Err(e) => return e,
        };
        let Some(answer) = query
            .get(..len)
            .and_then(|q| api::captive::dns_reply(q, reply))
            .and_then(|n| reply.get(..n))
        else {
            continue;
        };
        #[cfg(feature = "test-hooks")]
        crate::hooks::note_captive_dns_answer();
        let _ = socket.send(from, answer).await;
    }
}
