//! embassy-net station stack (DHCP, with the stored hostname in option 12). The AP stack arrives
//! with task 5.1.

use config::SystemConfig;
use embassy_net::{Config, DhcpConfig, Runner, Stack, StackResources};
use embassy_time::{Duration, Timer};
use esp_radio::wifi::Interface;
use log::{info, warn};
use static_cell::StaticCell;

use crate::config_task::with_config;
use crate::storage;

/// Socket slots of the station stack. In use now (task 4.4): DHCP, DNS, mDNS (one multicast UDP
/// socket) and the SNTP query socket (open only during a query) = 4, so 2 are spare. The HTTP
/// server (task 5.1, design D12) adds 7 connection sockets and sets this to 11; embassy-net
/// panics when a socket is added beyond it, so keep it at or above the count of live sockets.
static STA_RES: StaticCell<StackResources<6>> = StaticCell::new();

pub fn sta_stack(device: Interface, seed: u64) -> (Stack<'static>, Runner<'static, Interface>) {
    embassy_net::new(
        device,
        Config::dhcpv4(dhcp_config()),
        STA_RES.init(StackResources::new()),
        seed,
    )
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
        let ip = stack.config_v4().map(|c| c.address.address());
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

#[embassy_executor::task]
pub async fn net_task(mut runner: Runner<'static, Interface>) -> ! {
    runner.run().await
}
