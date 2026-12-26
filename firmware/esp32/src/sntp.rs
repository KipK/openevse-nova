//! The `sntp` task (change `m1-firmware-integration`, design D11, task 4.4; spec `network`
//! "SNTP queries the configured server on schedule", `m1-config` spec `wall-clock`).
//!
//! Every decision is `config::clock::SntpClient`, a host-tested sans-IO machine: when a query is
//! due, the retry and refresh schedule, the kiss-o'-death wait, the reply checks (nonce, mode,
//! stratum, leap indicator, round trip, plausibility, era). This task only does the I/O: it
//! tells the machine when the station has an address or lost it, resolves the stored server name
//! with embassy-net's DNS client (an IPv4 literal needs no lookup), draws the nonce from
//! `rng` (refused before the radio has started), sends one datagram from a UDP socket that lives
//! for that query only, and feeds what arrives back, from that server only, until the 5 s round
//! trip window ends.
//!
//! Hand-off to the charging core (design D3): an accepted sample is
//! `WALL_CLOCK.signal((monotonic ms at receive, Unix s))` and `CORE1_WAKE`, so core 1 adds the
//! time the sample waited and the wall clock does not carry the transfer delay. Nothing here
//! waits for core 1, and no lock is held across an `.await`: the client sits in a
//! `CriticalSectionRawMutex` mutex and every hold is one sans-IO call.
//!
//! The server is read once at start from the `system` record (a change is applied by the restart
//! the settings route triggers); an empty one disables the task. A DNS failure consumes its
//! schedule slot like a silent server (30 s, 60 s, ... up to 300 s), so a missing resolver never
//! turns into a query loop.
//!
//! Test images only: the UDP port comes from `NOVA_SNTP_PORT` at build time (default 123), because
//! the esp-emu gateway forwards to the host's loopback and an unprivileged test server cannot
//! bind port 123. A release image always uses 123 (`PORT`).

use core::cell::RefCell;

use config::clock::{ClockStatus, MAX_ROUND_TRIP_MS, REQUEST_LEN, ReplyOutcome, SntpClient};
use embassy_net::dns::DnsQueryType;
use embassy_net::udp::{PacketMetadata, UdpSocket};
use embassy_net::{IpAddress, IpEndpoint, Stack};
use embassy_sync::blocking_mutex::Mutex;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use log::{info, warn};
use static_cell::ConstStaticCell;

use crate::config_task::with_config;
use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::rng::{self, Purpose};
use crate::shared::{CORE1_WAKE, WALL_CLOCK};

#[cfg(feature = "test-hooks")]
const PORT: u16 = match option_env!("NOVA_SNTP_PORT") {
    Some(s) => port_from(s),
    None => 123,
};
#[cfg(not(feature = "test-hooks"))]
const PORT: u16 = 123;

#[cfg(feature = "test-hooks")]
const fn port_from(s: &str) -> u16 {
    let b = s.as_bytes();
    assert!(
        !b.is_empty() && b.len() <= 5,
        "NOVA_SNTP_PORT is a port number"
    );
    let (mut i, mut n) = (0, 0u32);
    while i < b.len() {
        assert!(b[i].is_ascii_digit(), "NOVA_SNTP_PORT is a port number");
        n = n * 10 + (b[i] - b'0') as u32;
        i += 1;
    }
    assert!(n >= 1 && n <= 65535, "NOVA_SNTP_PORT is a port number");
    n as u16
}

/// The name lookup is abandoned after this (embassy-net retries the query itself meanwhile).
const DNS_TIMEOUT: Duration = Duration::from_secs(8);
/// How often the station address is compared with the last one seen (as `net::sta_watch_task`).
const ADDRESS_POLL: Duration = Duration::from_secs(1);
/// After a refused nonce draw, which cannot happen once the station has an address.
const NO_NONCE_RETRY: Duration = Duration::from_secs(5);
/// Room for one reply datagram (48 bytes) and a few extension bytes; a larger one is dropped.
const DATAGRAM_BYTES: usize = 128;

/// The sans-IO machine, shared so the state snapshot can read the clock status and the counters
/// (task 5.x) without a copy that could disagree. `None` until the task starts.
static CLIENT: Mutex<CS, RefCell<Option<SntpClient>>> = Mutex::new(RefCell::new(None));

static RX_META: ConstStaticCell<[PacketMetadata; 2]> =
    ConstStaticCell::new([PacketMetadata::EMPTY; 2]);
static TX_META: ConstStaticCell<[PacketMetadata; 2]> =
    ConstStaticCell::new([PacketMetadata::EMPTY; 2]);
static RX_BUF: ConstStaticCell<[u8; DATAGRAM_BYTES]> = ConstStaticCell::new([0; DATAGRAM_BYTES]);
static TX_BUF: ConstStaticCell<[u8; DATAGRAM_BYTES]> = ConstStaticCell::new([0; DATAGRAM_BYTES]);

/// Socket storage, taken once when the task starts and lent to each query's socket.
struct Buffers {
    rx_meta: &'static mut [PacketMetadata; 2],
    rx: &'static mut [u8; DATAGRAM_BYTES],
    tx_meta: &'static mut [PacketMetadata; 2],
    tx: &'static mut [u8; DATAGRAM_BYTES],
}

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// `f` on the machine, as one short critical section (sans-IO calls only).
fn with_client<R>(f: impl FnOnce(&mut SntpClient) -> R) -> Option<R> {
    CLIENT.lock(|c| c.borrow_mut().as_mut().map(f))
}

/// The clock status the API reports. `None` before the task starts.
pub fn clock_status() -> Option<ClockStatus> {
    let now = now_ms();
    with_client(|c| c.status(now))
}

/// The Unix time now, `None` before a first sample.
pub fn unix_s() -> Option<u64> {
    let now = now_ms();
    with_client(|c| c.unix_s(now)).flatten()
}

/// `jump_count() > 0`: the API warns about a clock jump for the rest of the run (m1-api-v1 D6).
pub fn clock_jumped() -> bool {
    with_client(|c| c.jump_count() > 0).unwrap_or(false)
}

fn build_unix_s() -> u64 {
    crate::BUILD_UNIX_S.parse().unwrap_or(0)
}

#[embassy_executor::task]
pub async fn sntp_task(stack: Stack<'static>) -> ! {
    let server = with_config(|c| c.system().sntp_server.clone()).unwrap_or_default();
    CLIENT.lock(|c| {
        let mut client = SntpClient::new(build_unix_s());
        client.set_server_configured(now_ms(), !server.is_empty());
        *c.borrow_mut() = Some(client);
    });
    if server.is_empty() {
        info!("sntp: disabled, no server stored");
        core::future::pending::<()>().await;
    }
    info!("sntp: server '{}' port {}", server.as_str(), PORT);
    let mut buffers = Buffers {
        rx_meta: RX_META.take(),
        rx: RX_BUF.take(),
        tx_meta: TX_META.take(),
        tx: TX_BUF.take(),
    };
    let mut was_up = false;
    loop {
        let up = stack.is_config_up();
        if up != was_up {
            was_up = up;
            if up {
                info!("sntp: station has an address, first query now");
                with_client(|c| c.network_up(now_ms()));
            } else {
                info!("sntp: station address lost, queries paused");
                with_client(|c| c.network_down());
            }
        }
        if with_client(|c| c.query_due(now_ms())) == Some(true) {
            query(stack, &mut buffers, server.as_str()).await;
            continue;
        }
        // Sleep until the next query, at most `ADDRESS_POLL`, so an address change is seen soon.
        // Polling, not `Stack::wait_config_up/down`: embassy-net keeps ONE waker for them, so two
        // tasks waiting on it (this one and `mdns`) wake each other in a loop and starve the
        // executor (seen at L2 as a 50 % slower emulator while the station had no address).
        let until_next = with_client(|c| c.next_deadline_ms())
            .flatten()
            .map_or(ADDRESS_POLL, |t| {
                Duration::from_millis(t.saturating_sub(now_ms())).min(ADDRESS_POLL)
            });
        Timer::after(until_next).await;
    }
}

/// One query: resolve, draw the nonce, send, wait for an accepted reply for at most the round
/// trip window. The schedule advances in `start_query`, whatever happens after.
async fn query(stack: Stack<'static>, buffers: &mut Buffers, server: &str) {
    let address = resolve(stack, server).await;
    let mut nonce = [0u8; 8];
    if rng::fill(Purpose::SntpNonce, &mut nonce).is_err() {
        Timer::after(NO_NONCE_RETRY).await;
        return;
    }
    let sent_ms = now_ms();
    let Some(Some(request)) = with_client(|c| c.start_query(sent_ms, nonce)) else {
        return;
    };
    let Some(address) = address else {
        warn!("sntp: '{}' did not resolve", server);
        log_next_query("name lookup failed");
        return;
    };
    let remote = IpEndpoint::new(address, PORT);
    info!("sntp: query sent to {}", remote);
    match exchange(stack, buffers, remote, &request).await {
        Exchange::Accepted => {}
        Exchange::Failed(why) => log_next_query(why),
    }
}

async fn resolve(stack: Stack<'static>, server: &str) -> Option<IpAddress> {
    match with_timeout(DNS_TIMEOUT, stack.dns_query(server, DnsQueryType::A)).await {
        Ok(Ok(found)) => found.first().copied(),
        Ok(Err(e)) => {
            warn!("sntp: name lookup failed: {:?}", e);
            None
        }
        Err(_) => {
            warn!("sntp: name lookup timed out");
            None
        }
    }
}

enum Exchange {
    Accepted,
    Failed(&'static str),
}

/// Send `request` to `remote` and feed the machine what comes back from that endpoint until a
/// sample is accepted or the round trip window ends. A refused reply (wrong nonce, stratum 0, leap
/// alarm, implausible time) is logged and the wait goes on: only the machine's verdict counts, and
/// a kiss-o'-death ends the wait (the machine then holds the next query for an hour).
async fn exchange(
    stack: Stack<'static>,
    buffers: &mut Buffers,
    remote: IpEndpoint,
    request: &[u8; REQUEST_LEN],
) -> Exchange {
    let mut socket = UdpSocket::new(
        stack,
        &mut buffers.rx_meta[..],
        &mut buffers.rx[..],
        &mut buffers.tx_meta[..],
        &mut buffers.tx[..],
    );
    if let Err(e) = socket.bind(0) {
        warn!("sntp: bind failed: {:?}", e);
        return Exchange::Failed("socket error");
    }
    if let Err(e) = socket.send_to(request, remote).await {
        warn!("sntp: send failed: {:?}", e);
        return Exchange::Failed("send failed");
    }
    let started = Instant::now();
    let window = Duration::from_millis(MAX_ROUND_TRIP_MS);
    let mut datagram = [0u8; DATAGRAM_BYTES];
    loop {
        let left = window
            .checked_sub(started.elapsed())
            .unwrap_or(Duration::MIN);
        let (len, meta) = match with_timeout(left, socket.recv_from(&mut datagram)).await {
            Ok(Ok(received)) => received,
            Ok(Err(e)) => {
                warn!("sntp: receive failed: {:?}", e);
                return Exchange::Failed("receive failed");
            }
            Err(_) => {
                warn!("sntp: no accepted reply within {} ms", MAX_ROUND_TRIP_MS);
                return Exchange::Failed("no reply");
            }
        };
        let received_ms = now_ms();
        if meta.endpoint != remote {
            warn!("sntp: datagram from {} ignored", meta.endpoint);
            continue;
        }
        let verdict = with_client(|c| c.on_reply(received_ms, &datagram[..len]));
        match verdict {
            Some(ReplyOutcome::Accepted { unix_s, jump_s }) => {
                // The monotonic receive time travels with the sample (design D3).
                WALL_CLOCK.signal((received_ms, unix_s));
                CORE1_WAKE.signal(());
                info!(
                    "sntp: sample accepted, unix {} s, round trip {} ms",
                    unix_s,
                    received_ms - started.as_millis()
                );
                if let Some(step) = jump_s {
                    warn!("sntp: clock jump of {} s", step);
                }
                log_status();
                return Exchange::Accepted;
            }
            Some(ReplyOutcome::Refused(why)) => {
                warn!("sntp: reply refused: {:?}", why);
                if matches!(why, config::clock::Refusal::KissODeath) {
                    return Exchange::Failed("kiss-o'-death");
                }
            }
            None => return Exchange::Failed("no client"),
        }
    }
}

/// Where the schedule stands after a failed query: the status line the L2 backoff test reads.
fn log_next_query(why: &str) {
    let now = now_ms();
    match with_client(|c| c.next_deadline_ms()).flatten() {
        Some(t) => info!(
            "sntp: {}, next query in {} s",
            why,
            t.saturating_sub(now) / 1000
        ),
        None => info!("sntp: {}, no query scheduled", why),
    }
    log_status();
}

fn log_status() {
    let Some((ignored, implausible, jump)) =
        with_client(|c| (c.ignored_count(), c.implausible_count(), c.jump_warning()))
    else {
        return;
    };
    info!(
        "sntp: clock {:?}, refused replies {}, implausible {}, jump warning {}",
        clock_status(),
        ignored,
        implausible,
        jump
    );
}
