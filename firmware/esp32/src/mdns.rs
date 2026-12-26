//! mDNS responder on the station stack (change `m1-firmware-integration`, task 4.3, design D11;
//! change `own-mdns-responder`; spec `network` "mDNS announces the hostname"): `<hostname>.local`
//! (A record) and an `_http._tcp` service on port 80 (PTR, SRV and TXT records), answered while the
//! station has an IPv4 address (mDNS is a station-side name; the access point's phones use its
//! address).
//!
//! The answers are `api::mdns` (pure, host-tested); this task owns the socket, on the station's
//! embassy-net stack. Each address has a socket of its own: it is announced, and the address is
//! compared again at least every [`ADDRESS_POLL`] and before every reply, so no reply carries an old
//! one (`own-mdns-responder` D5).
//!
//! smoltcp never gives up on a packet for a neighbour that does not answer ARP, and every later one
//! waits behind it. So a packet has [`SEND_TIMEOUT`] to leave, then the socket starts again, which
//! drops it (D6).
//!
//! The hostname is the `system` record's, read once when the task starts like the `wifi` task
//! does (a staged hostname applies at the next restart); the fail-safe `nova-<id>` when the
//! configuration is not installed.
//!
//! Nothing here holds a Wi-Fi event subscription (the 4 event slots belong to the `wifi` task and
//! the DHCP/HTTP tasks, see `wifi.rs`): the address is polled from the stack, as
//! `net::sta_watch_task` does, and not awaited with `wait_config_up`, which shares one waker with
//! `wait_link_down` (`wifi/join_run.rs`): the two can wake each other in a loop while there is a
//! link but no address. Nothing here touches the control turn: this task runs on core 0 and only
//! waits on UDP and timers.
//!
//! Memory: 1 KiB each for the socket's receive and transmit buffers and for the reply, all static,
//! no heap. A datagram above 1 KiB is dropped by the stack.

use core::net::Ipv4Addr;

use api::mdns::{Destination, PORT, Responder};
use config::SystemConfig;
use embassy_net::udp::{PacketMetadata, UdpSocket};
use embassy_net::{IpEndpoint, Stack};
use embassy_time::{Duration, Timer, with_timeout};
use heapless::String;
use log::{info, warn};
use static_cell::ConstStaticCell;

use crate::config_task::with_config;
use crate::net::station_address;
use crate::storage;

/// Size of the socket's buffers and of the reply's.
const BUF_BYTES: usize = 1024;
/// Datagrams that the socket holds, each way.
const SLOTS: usize = 4;
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
/// IP hop limit of what is sent (RFC 6762 section 11); smoltcp's default is 64.
const HOP_LIMIT: u8 = 255;
/// How often the station address is read.
const ADDRESS_POLL: Duration = Duration::from_secs(1);
/// How long a packet has to leave.
const SEND_TIMEOUT: Duration = Duration::from_millis(2000);
/// Pause before trying again when the socket cannot be set up.
const RESTART_PAUSE: Duration = Duration::from_secs(5);

/// The receive, transmit and reply buffers. Zeros only, so that they cost no flash: the packet slots
/// of the socket, which are not zeros, are in the task.
static BUFFERS: ConstStaticCell<[[u8; BUF_BYTES]; 3]> = ConstStaticCell::new([[0; BUF_BYTES]; 3]);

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

#[embassy_executor::task]
pub async fn mdns_task(stack: Stack<'static>) -> ! {
    let hostname = hostname();
    let [rx, tx, reply] = BUFFERS.take();
    let mut rx_slots = [PacketMetadata::EMPTY; SLOTS];
    let mut tx_slots = [PacketMetadata::EMPTY; SLOTS];
    let mut socket = UdpSocket::new(stack, &mut rx_slots, rx, &mut tx_slots, tx);
    // Kept across `close`.
    socket.set_hop_limit(Some(HOP_LIMIT));
    let group = IpEndpoint::new(GROUP.into(), PORT);
    loop {
        let Some(ip) = station_address(stack) else {
            Timer::after(ADDRESS_POLL).await;
            continue;
        };
        // Closing empties the buffers: nothing from before is sent or answered.
        socket.close();
        let ready = socket.bind(PORT).is_ok() && stack.join_multicast_group(GROUP).is_ok();
        let Some(responder) = Responder::new(&hostname, ip.octets()).filter(|_| ready) else {
            warn!("mdns: cannot start");
            Timer::after(RESTART_PAUSE).await;
            continue;
        };
        info!("mdns: announcing {}.local at {}", hostname.as_str(), ip);
        let mut message = responder.announcement(reply).map(|len| (len, group));
        loop {
            if let Some((len, to)) = message
                && let Some(data) = reply.get(..len)
            {
                let sent = with_timeout(SEND_TIMEOUT, async {
                    let queued = socket.send_to(data, to).await;
                    socket.flush().await;
                    queued
                })
                .await;
                match sent {
                    Ok(Ok(())) => {}
                    // Only a sender's port or address 0 gets here; the peers ask again.
                    Ok(Err(e)) => warn!("mdns: reply not sent: {:?}", e),
                    Err(_) => {
                        warn!("mdns: send timed out, restarting");
                        break;
                    }
                }
            }
            message = with_timeout(
                ADDRESS_POLL,
                socket.recv_from_with(|query, meta| {
                    let from = meta.endpoint;
                    let (len, to) = responder.reply(query, from.port, reply)?;
                    Some(match to {
                        Destination::Multicast => (len, group),
                        Destination::Sender => (len, from),
                    })
                }),
            )
            .await
            .ok()
            .flatten();
            if station_address(stack) != Some(ip) {
                info!("mdns: station address changed, restarting");
                break;
            }
        }
    }
}
