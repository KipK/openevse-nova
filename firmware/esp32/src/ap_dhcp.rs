//! The provisioning access point's DHCP server (change `m1-firmware-integration`, task 5.1,
//! design D10, D11): without it a phone that joined the access point gets no address and cannot
//! reach the HTTP server. `edge-dhcp` (no_std, no alloc, MIT OR Apache-2.0, the family of the
//! `edge-mdns` responder) runs over `edge-nal-embassy`'s UDP socket on the access point's stack.
//!
//! Leases: 4 addresses (`.2` to `.5`), the same number as the radio's cap of 4 associated clients
//! (`config::wifi::AP_MAX_CLIENTS`), so a client that is associated can always get one; the table is 4
//! entries and a lease lasts 10 minutes, so a client that left frees its address soon (the server
//! hands out an expired lease's address once the range is used up). The gateway is the access
//! point itself, there is no DNS server (the answer would have to come from the internet, which
//! the access point does not have).
//!
//! The server listens from boot: the stack has its static address from the start and the socket
//! needs no link. No Wi-Fi event subscription and no wait on `Stack::wait_config_up`.
//!
//! Memory: all static. One UDP socket with a 768 B buffer each way (a DHCP message is at most
//! 576 B, the minimum every client must accept).

use core::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

use edge_dhcp::io::{self, DEFAULT_SERVER_PORT};
use edge_dhcp::server::{Server, ServerOptions};
use edge_nal::UdpBind;
use edge_nal_embassy::{Udp, UdpBuffers};
use embassy_net::Stack;
use embassy_time::{Duration, Timer};
use log::{info, warn};
use static_cell::StaticCell;

use crate::net::AP_ADDRESS;

/// At most this many leases: the radio's client cap (`config::wifi::AP_MAX_CLIENTS`).
const LEASES: usize = 4;
const LEASE_SECS: u32 = 600;
const BUF_BYTES: usize = 768;
/// Pause before starting again after the server stopped on an error.
const RESTART_PAUSE: Duration = Duration::from_secs(5);

static UDP_BUFFERS: StaticCell<UdpBuffers<1, BUF_BYTES, BUF_BYTES, 2>> = StaticCell::new();

#[embassy_executor::task]
pub async fn ap_dhcp_task(stack: Stack<'static>) -> ! {
    let udp = Udp::new(stack, UDP_BUFFERS.init(UdpBuffers::new()));
    let mut server = Server::<_, LEASES>::new_with_et(AP_ADDRESS);
    let [a, b, c, _] = AP_ADDRESS.octets();
    server.range_start = Ipv4Addr::new(a, b, c, 2);
    server.range_end = Ipv4Addr::new(a, b, c, 1 + LEASES as u8);
    let mut gateway = [AP_ADDRESS; 1];
    let mut options = ServerOptions::new(AP_ADDRESS, Some(&mut gateway));
    options.lease_duration_secs = LEASE_SECS;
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
