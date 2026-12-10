//! embassy-net station stack (DHCP). The AP stack arrives with task 5.1, DHCP options, mDNS and
//! SNTP with tasks 4.2 to 4.4.

use embassy_net::{Config, Runner, Stack, StackResources};
use embassy_time::{Duration, Timer};
use esp_radio::wifi::Interface;
use log::info;
use static_cell::StaticCell;

static STA_RES: StaticCell<StackResources<6>> = StaticCell::new();

pub fn sta_stack(device: Interface, seed: u64) -> (Stack<'static>, Runner<'static, Interface>) {
    embassy_net::new(
        device,
        Config::dhcpv4(Default::default()),
        STA_RES.init(StackResources::new()),
        seed,
    )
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
