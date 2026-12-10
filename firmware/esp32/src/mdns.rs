//! mDNS responder on the station stack (change `m1-firmware-integration`, task 4.3, design D11,
//! spec `network` "mDNS announces the hostname"): `<hostname>.local` (A record) and an
//! `_http._tcp` service on port 80 (PTR, SRV and TXT records), answered while the station has an
//! IPv4 address.
//!
//! The responder is `edge-mdns` (no_std, no alloc, on crates.io, the one the M0 spike measured)
//! over `edge-nal-embassy`'s UDP socket on the station's embassy-net stack. It is restarted
//! whenever the station address changes or goes away, so it never answers with a stale address,
//! and it is not running while the station has none (the access point has no stack yet, task 5.1,
//! and mDNS is a station-side name anyway).
//!
//! The hostname is the `system` record's, read once when the task starts like the `wifi` task
//! does (a staged hostname applies at the next restart); the fail-safe `nova-<id>` when the
//! configuration is not installed.
//!
//! Nothing here holds a Wi-Fi event subscription (the 4 event slots belong to the `wifi` task and
//! the DHCP/HTTP tasks, see `wifi.rs`): the address is polled from the stack, as
//! `net::sta_watch_task` does. Nothing here touches the control turn: this task runs on core 0 and
//! only waits on UDP and timers.
//!
//! Memory: the socket has one 1 KiB receive and one 1 KiB transmit buffer, so a datagram above
//! 1 KiB is dropped by the stack and never reaches `recv_buf` (no truncation error can stop the
//! responder); 1 KiB each for the responder's receive and send buffers. All static, no heap.

use core::net::{Ipv4Addr, Ipv6Addr};

use config::SystemConfig;
use edge_mdns::{
    HostAnswersMdnsHandler,
    buf::VecBufAccess,
    domain::base::Ttl,
    host::{Host, Service, ServiceAnswers},
    io::{self, IPV4_DEFAULT_SOCKET, Mdns, MdnsIoError},
};
use edge_nal::UdpSplit;
use edge_nal_embassy::{Udp, UdpBuffers, UdpError};
use embassy_futures::select::{Either, select};
use embassy_net::Stack;
use embassy_sync::{blocking_mutex::raw::NoopRawMutex, signal::Signal};
use embassy_time::{Duration, Timer};
use heapless::String;
use log::{info, warn};
use static_cell::StaticCell;

use crate::config_task::with_config;
use crate::storage;

/// Size of the socket's buffers and of the responder's.
const BUF_BYTES: usize = 1024;
/// TTL of the records. Short, so a unit that leaves the network is forgotten quickly; the
/// responder re-announces on its own schedule.
const TTL_S: u32 = 60;
/// Pause before starting again after the responder stopped on an error.
const RESTART_PAUSE: Duration = Duration::from_secs(5);
/// How often the station address is compared with the announced one.
const ADDRESS_POLL: Duration = Duration::from_secs(1);

static UDP_BUFFERS: StaticCell<UdpBuffers<1, BUF_BYTES, BUF_BYTES, 4>> = StaticCell::new();

/// The stored hostname, or the fail-safe `nova-<id>`. Copied into this crate's `heapless` (the
/// `config` crate's `String` is another major version).
fn hostname() -> String<32> {
    let stored = with_config(|c| String::try_from(c.system().hostname.as_str()).ok()).flatten();
    stored.unwrap_or_else(|| {
        warn!("mdns: configuration not installed, fail-safe hostname");
        let fail_safe = SystemConfig::fail_safe(storage::device_id());
        String::try_from(fail_safe.hostname.as_str()).unwrap_or_default()
    })
}

fn station_ip(stack: Stack<'static>) -> Option<Ipv4Addr> {
    stack.config_v4().map(|c| c.address.address())
}

/// Returns when the station address is no longer `ip`.
async fn address_changed(stack: Stack<'static>, ip: Ipv4Addr) {
    while station_ip(stack) == Some(ip) {
        Timer::after(ADDRESS_POLL).await;
    }
}

#[embassy_executor::task]
pub async fn mdns_task(stack: Stack<'static>) -> ! {
    let hostname = hostname();
    let udp = Udp::new(stack, UDP_BUFFERS.init(UdpBuffers::new()));
    loop {
        stack.wait_config_up().await;
        let Some(ip) = station_ip(stack) else {
            continue;
        };
        info!("mdns: announcing {}.local at {}", hostname.as_str(), ip);
        match select(
            respond(&udp, hostname.as_str(), ip),
            address_changed(stack, ip),
        )
        .await
        {
            // `run` only ends on an error; the pause keeps a persistent one from spinning.
            Either::First(result) => {
                warn!("mdns: stopped: {:?}", result);
                Timer::after(RESTART_PAUSE).await;
            }
            Either::Second(()) => info!("mdns: station address changed, restarting"),
        }
    }
}

/// Answer for `hostname.local` at `ip` until an error or until dropped.
async fn respond(udp: &Udp<'_>, hostname: &str, ip: Ipv4Addr) -> Result<(), MdnsIoError<UdpError>> {
    let mut socket = io::bind(udp, IPV4_DEFAULT_SOCKET, Some(Ipv4Addr::UNSPECIFIED), None).await?;
    let (recv, send) = socket.split();

    let host = Host {
        hostname,
        ipv4: ip,
        ipv6: Ipv6Addr::UNSPECIFIED,
        ttl: Ttl::from_secs(TTL_S),
    };
    let service = Service {
        name: hostname,
        priority: 0,
        weight: 0,
        service: "_http",
        protocol: "_tcp",
        port: 80,
        service_subtypes: &[],
        txt_kvs: &[("path", "/")],
    };

    let recv_buf = VecBufAccess::<NoopRawMutex, BUF_BYTES>::new();
    let send_buf = VecBufAccess::<NoopRawMutex, BUF_BYTES>::new();
    let signal = Signal::<NoopRawMutex, ()>::new();
    // The generator only spreads the 20 to 120 ms answer delay of RFC 6762 (shared answers): it
    // is not a secret, so the plain hardware `Rng` is enough (the TRNG rules of task 4.5 are for
    // tokens, salts and nonces).
    let mdns = Mdns::new(
        Some(Ipv4Addr::UNSPECIFIED),
        None,
        recv,
        send,
        &recv_buf,
        &send_buf,
        esp_hal::rng::Rng::new(),
        &signal,
    );
    // `ServiceAnswers` already answers the host's A record as well as the service records.
    mdns.run(HostAnswersMdnsHandler::new(ServiceAnswers::new(
        &host, &service,
    )))
    .await
}
