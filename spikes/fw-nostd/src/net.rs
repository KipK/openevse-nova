//! embassy-net stacks: one on the Wi-Fi station interface (DHCP), one on the soft-AP interface
//! (static 192.168.4.1/24 + a small DHCP server for the provisioning fallback).

use core::net::Ipv4Addr;

use embassy_net::{Config, Ipv4Cidr, Runner, Stack, StackResources, StaticConfigV4};
use esp_radio::wifi::Interface;
use static_cell::StaticCell;

pub const AP_IP: Ipv4Addr = Ipv4Addr::new(192, 168, 4, 1);

// Sockets: STA = DHCP + DNS + mDNS UDP + 2 HTTP + MQTT + TLS + OTA (+ spare); AP = DHCP server
// + 2 HTTP.
static STA_RES: StaticCell<StackResources<12>> = StaticCell::new();
static AP_RES: StaticCell<StackResources<6>> = StaticCell::new();

pub fn sta_stack(device: Interface, seed: u64) -> (Stack<'static>, Runner<'static, Interface>) {
    embassy_net::new(
        device,
        Config::dhcpv4(Default::default()),
        STA_RES.init(StackResources::new()),
        seed,
    )
}

pub fn ap_stack(device: Interface, seed: u64) -> (Stack<'static>, Runner<'static, Interface>) {
    let config = Config::ipv4_static(StaticConfigV4 {
        address: Ipv4Cidr::new(AP_IP, 24),
        gateway: Some(AP_IP),
        dns_servers: Default::default(),
    });
    embassy_net::new(device, config, AP_RES.init(StackResources::new()), seed)
}

#[embassy_executor::task(pool_size = 2)]
pub async fn net_task(mut runner: Runner<'static, Interface>) -> ! {
    runner.run().await
}
