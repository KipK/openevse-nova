//! The two embassy-net stacks: the station's (DHCP client, with the stored hostname in option 12) and
//! the provisioning access point's (static address, the DHCP server of `ap_dhcp`). Task 5.1.
//!
//! No task here or in `http` waits on `Stack::wait_config_up`: embassy-net keeps one waker for it,
//! so two waiters wake each other in a loop (design D11). A TCP listener needs no address (it
//! accepts on any the interface gets), the access point's address is static, and the station's is
//! read from `config_v4()` when a request or a log line needs it.

use core::net::Ipv4Addr;

use config::SystemConfig;
use embassy_net::{Config, DhcpConfig, Ipv4Cidr, Runner, Stack, StackResources, StaticConfigV4};
use embassy_time::{Duration, Timer};
use esp_radio::wifi::Interface;
use log::{info, warn};
use static_cell::StaticCell;

use crate::config_task::with_config;
use crate::storage;

/// Socket slots of the station stack (embassy-net counts its own DNS and DHCP sockets in them):
/// DNS + DHCP + mDNS (one multicast UDP socket) + the SNTP query socket + the 7 HTTP connection
/// sockets (design D12) = 11 (design D11). embassy-net panics when a socket is added beyond it,
/// so keep it at or above the count of live sockets; MQTT (M3) adds one.
pub const STA_HTTP_TASKS: usize = 7;
static STA_RES: StaticCell<StackResources<{ 4 + STA_HTTP_TASKS }>> = StaticCell::new();

/// The access point's stack: its DNS socket + the DHCP server's socket + the 2 HTTP connection
/// sockets (design D12) = 4.
pub const AP_HTTP_TASKS: usize = 2;
static AP_RES: StaticCell<StackResources<{ 2 + AP_HTTP_TASKS }>> = StaticCell::new();

/// The access point's own address and the 4 leases handed out above it (`ap_dhcp`). Upstream's
/// default network, so a phone that has joined an OpenEVSE access point before finds the same one.
pub const AP_ADDRESS: Ipv4Addr = Ipv4Addr::new(192, 168, 4, 1);

pub fn sta_stack(device: Interface, seed: u64) -> (Stack<'static>, Runner<'static, Interface>) {
    embassy_net::new(
        device,
        Config::dhcpv4(dhcp_config()),
        STA_RES.init(StackResources::new()),
        seed,
    )
}

/// The access point's stack: a static /24 address from the start (the interface only has a link
/// while the radio runs the access point), no DHCP client.
pub fn ap_stack(device: Interface, seed: u64) -> (Stack<'static>, Runner<'static, Interface>) {
    embassy_net::new(
        device,
        Config::ipv4_static(StaticConfigV4 {
            address: Ipv4Cidr::new(AP_ADDRESS, 24),
            gateway: None,
            dns_servers: Default::default(),
        }),
        AP_RES.init(StackResources::new()),
        seed,
    )
}

/// The station's IPv4 address, once it has one.
pub fn station_address(stack: Stack<'static>) -> Option<Ipv4Addr> {
    stack.config_v4().map(|c| c.address.address())
}

/// DHCP option 12 = the stored hostname (task 4.2, spec `network`), so the router registers Nova
/// under it rather than a default name. Read once: like every `system` field, a new hostname applies
/// at the next restart. No option 15 (owner decision 2026-12-10, `m1-api-v1` D9): Nova takes no
/// name from the lease.
fn dhcp_config() -> DhcpConfig {
    let hostname = with_config(|c| c.system().hostname.clone()).unwrap_or_else(|| {
        // Not reachable (`main` installs the manager before building the stack); same fail-safe
        // hostname as the access point's SSID in that case.
        SystemConfig::fail_safe(storage::device_id()).hostname
    });
    let mut config = DhcpConfig::default();
    // Both bounds are 32 bytes (config's `String<32>`, embassy-net's `MAX_HOSTNAME_LEN`), so this
    // cannot fail; if a bound ever shrank, the lease is still taken, without option 12.
    config.hostname = heapless::String::try_from(hostname.as_str()).ok();
    match &config.hostname {
        Some(h) => info!("net: DHCP hostname (option 12) {}", h),
        None => warn!("net: hostname does not fit DHCP option 12, not sent"),
    }
    config
}

/// Log the station address once per change.
#[embassy_executor::task]
pub async fn sta_watch_task(stack: Stack<'static>) -> ! {
    let mut last = None;
    loop {
        let ip = station_address(stack);
        if ip != last {
            match ip {
                Some(ip) => info!("net: station address {}", ip),
                None => info!("net: station address lost"),
            }
            last = ip;
        }
        Timer::after(Duration::from_secs(1)).await;
    }
}

/// One runner per stack (station and access point).
#[embassy_executor::task(pool_size = 2)]
pub async fn net_task(mut runner: Runner<'static, Interface>) -> ! {
    runner.run().await
}
