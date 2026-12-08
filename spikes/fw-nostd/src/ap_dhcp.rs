//! DHCP server on the provisioning AP, so a phone gets an address and can reach 192.168.4.1.

use core::net::{Ipv4Addr, SocketAddr};

use edge_dhcp::{
    io::{DEFAULT_SERVER_PORT, server},
    server::{Server, ServerOptions},
};
use edge_nal::UdpBind;
use edge_nal_embassy::{Udp, UdpBuffers};
use embassy_net::Stack;
use embassy_time::{Duration, Timer};
use log::{info, warn};
use static_cell::StaticCell;

use crate::net::AP_IP;

static UDP_BUFFERS: StaticCell<UdpBuffers<1, 576, 576, 2>> = StaticCell::new();

#[embassy_executor::task]
pub async fn ap_dhcp_task(stack: Stack<'static>) -> ! {
    let buffers = UDP_BUFFERS.init(UdpBuffers::new());
    let udp = Udp::new(stack, buffers);
    let mut leases = Server::<_, 4>::new_with_et(AP_IP);
    let mut gateways = [Ipv4Addr::UNSPECIFIED; 1];
    let options = ServerOptions::new(AP_IP, Some(&mut gateways));
    let mut buf = [0u8; 576];

    loop {
        stack.wait_link_up().await;
        let addr = SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), DEFAULT_SERVER_PORT);
        match udp.bind(addr).await {
            Ok(mut socket) => {
                info!("ap-dhcp: serving on {}", AP_IP);
                if let Err(e) = server::run(&mut leases, &options, &mut socket, &mut buf).await {
                    warn!("ap-dhcp: stopped: {:?}", e);
                }
            }
            Err(e) => warn!("ap-dhcp: bind failed: {:?}", e),
        }
        Timer::after(Duration::from_secs(2)).await;
    }
}
