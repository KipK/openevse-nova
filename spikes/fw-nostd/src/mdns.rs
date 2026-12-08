//! mDNS announce: `nova-spike.local` (A record) and an `_http._tcp` service on port 80.

use core::net::Ipv4Addr;

use edge_mdns::{
    HostAnswersMdnsHandler,
    buf::VecBufAccess,
    domain::base::Ttl,
    host::{Host, Service, ServiceAnswers},
    io::{self, IPV4_DEFAULT_SOCKET, Mdns},
};
use edge_nal_embassy::{Udp, UdpBuffers};
use embassy_net::Stack;
use embassy_sync::{blocking_mutex::raw::NoopRawMutex, signal::Signal};
use embassy_time::{Duration, Timer};
use esp_hal::rng::Rng;
use log::{info, warn};
use static_cell::StaticCell;

use edge_nal::UdpSplit;

const HOSTNAME: &str = "nova-spike";

static UDP_BUFFERS: StaticCell<UdpBuffers<1, 1024, 1024, 4>> = StaticCell::new();

#[embassy_executor::task]
pub async fn mdns_task(stack: Stack<'static>) -> ! {
    let buffers = UDP_BUFFERS.init(UdpBuffers::new());
    let udp = Udp::new(stack, buffers);

    loop {
        stack.wait_config_up().await;
        let Some(cfg) = stack.config_v4() else {
            continue;
        };
        let ip: Ipv4Addr = cfg.address.address();
        info!("mdns: announcing {}.local at {}", HOSTNAME, ip);
        if let Err(e) = announce(&udp, ip).await {
            warn!("mdns: stopped: {:?}", e);
        }
        Timer::after(Duration::from_secs(5)).await;
    }
}

async fn announce(
    udp: &Udp<'_>,
    ip: Ipv4Addr,
) -> Result<(), edge_mdns::io::MdnsIoError<edge_nal_embassy::UdpError>> {
    let mut socket = io::bind(udp, IPV4_DEFAULT_SOCKET, Some(Ipv4Addr::UNSPECIFIED), None).await?;
    let (recv, send) = socket.split();

    let host = Host {
        hostname: HOSTNAME,
        ipv4: ip,
        ipv6: core::net::Ipv6Addr::UNSPECIFIED,
        ttl: Ttl::from_secs(60),
    };
    let service = Service {
        name: HOSTNAME,
        priority: 0,
        weight: 0,
        service: "_http",
        protocol: "_tcp",
        port: 80,
        service_subtypes: &[],
        txt_kvs: &[("fw", "nostd-spike")],
    };

    let recv_buf = VecBufAccess::<NoopRawMutex, 1500>::new();
    let send_buf = VecBufAccess::<NoopRawMutex, 1500>::new();
    let signal = Signal::<NoopRawMutex, ()>::new();
    let mdns = Mdns::new(
        Some(Ipv4Addr::UNSPECIFIED),
        None,
        recv,
        send,
        &recv_buf,
        &send_buf,
        Rng::new(),
        &signal,
    );

    // `ServiceAnswers` already answers the host's A record as well as the service records.
    mdns.run(HostAnswersMdnsHandler::new(ServiceAnswers::new(
        &host, &service,
    )))
    .await
}
