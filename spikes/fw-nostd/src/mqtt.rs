//! MQTT (v5, rust-mqtt 0.6) to a LAN broker, no TLS. Publishes a status line every 10 s and
//! subscribes to `nova/spike/cmd`; incoming publishes are only logged.

use core::net::Ipv4Addr;
use core::num::NonZero;
use core::str::FromStr;

use alloc::format;
use embassy_futures::select::{Either, select};
use embassy_net::{Stack, dns::DnsQueryType, tcp::TcpSocket};
use embassy_time::{Duration, Timer};
use log::{info, warn};
use rust_mqtt::{
    Bytes,
    buffer::AllocBuffer,
    client::{
        Client,
        event::Event,
        options::{ConnectOptions, PublicationOptions, SubscriptionOptions, TopicReference},
    },
    config::KeepAlive,
    types::{MqttBinary, MqttString, TopicFilter, TopicName},
};

use crate::heap;

const HOST: Option<&str> = option_env!("NOVA_MQTT_HOST");
const PORT: u16 = 1883;
/// Optional broker credentials, build time only (never committed).
const USER: Option<&str> = option_env!("NOVA_MQTT_USER");
const PASS: Option<&str> = option_env!("NOVA_MQTT_PASS");
const TOPIC_STATUS: &str = "nova/spike/status";
const TOPIC_CMD: &str = "nova/spike/cmd";

/// Resolve an IPv4 literal or a name (DNS A record).
pub async fn resolve(stack: Stack<'static>, host: &str) -> Option<Ipv4Addr> {
    if let Ok(ip) = Ipv4Addr::from_str(host) {
        return Some(ip);
    }
    match stack.dns_query(host, DnsQueryType::A).await {
        Ok(addrs) => addrs.first().map(|a| match a {
            embassy_net::IpAddress::Ipv4(v4) => *v4,
        }),
        Err(e) => {
            warn!("dns: {} failed: {:?}", host, e);
            None
        }
    }
}

#[embassy_executor::task]
pub async fn mqtt_task(stack: Stack<'static>) -> ! {
    let Some(host) = HOST else {
        info!("mqtt: NOVA_MQTT_HOST not set at build time, task idle");
        loop {
            Timer::after(Duration::from_secs(3600)).await;
        }
    };
    let mut rx_buf = [0u8; 1024];
    let mut tx_buf = [0u8; 1024];

    loop {
        stack.wait_config_up().await;
        if let Err(e) = session(stack, host, &mut rx_buf, &mut tx_buf).await {
            warn!("mqtt: session ended: {}", e);
        }
        Timer::after(Duration::from_secs(5)).await;
    }
}

async fn session(
    stack: Stack<'static>,
    host: &str,
    rx_buf: &mut [u8],
    tx_buf: &mut [u8],
) -> Result<(), &'static str> {
    let ip = resolve(stack, host).await.ok_or("resolve")?;
    let mut socket = TcpSocket::new(stack, rx_buf, tx_buf);
    socket.set_timeout(Some(Duration::from_secs(20)));
    socket
        .connect((ip, PORT))
        .await
        .map_err(|_| "tcp connect")?;

    let mut buffer = AllocBuffer;
    let mut client = Client::<'_, '_, _, _, 1, 1, 1, 1, 8, 0, 0>::new(&mut buffer);

    let mut options = ConnectOptions::new()
        .clean_start()
        .keep_alive(KeepAlive::Seconds(NonZero::new(30).ok_or("keepalive")?));
    if let Some(user) = USER {
        options = options.user_name(MqttString::from_str(user).map_err(|_| "mqtt user")?);
    }
    if let Some(pass) = PASS {
        options = options.password(MqttBinary::try_from(pass).map_err(|_| "mqtt password")?);
    }
    let client_id = MqttString::from_str("nova-spike-nostd").map_err(|_| "client id")?;
    client
        .connect(socket, &options, Some(client_id))
        .await
        .map_err(|_| "mqtt connect")?;
    info!("mqtt: connected to {}:{}", ip, PORT);

    let cmd_topic = MqttString::from_str(TOPIC_CMD).map_err(|_| "topic")?;
    client
        .subscribe(
            TopicFilter::new(cmd_topic.as_borrowed()).ok_or("filter")?,
            &SubscriptionOptions::new(),
        )
        .await
        .map_err(|_| "subscribe")?;

    let status_topic = MqttString::from_str(TOPIC_STATUS).map_err(|_| "topic")?;
    let status_name = TopicName::new(status_topic).ok_or("topic name")?;
    let mut last_publish = embassy_time::Instant::now();

    loop {
        let until_publish = Duration::from_secs(10)
            .checked_sub(last_publish.elapsed())
            .unwrap_or(Duration::from_millis(0));
        match select(Timer::after(until_publish), client.poll_header()).await {
            Either::First(()) => {
                let payload = format!("free_heap={}", heap::free());
                let options =
                    PublicationOptions::new(TopicReference::Name(status_name.as_borrowed()));
                client
                    .publish(&options, Bytes::from(payload.as_bytes()))
                    .await
                    .map_err(|_| "publish")?;
                last_publish = embassy_time::Instant::now();
            }
            Either::Second(header) => {
                let header = header.map_err(|_| "poll header")?;
                match client.poll_body(header).await.map_err(|_| "poll body")? {
                    Event::Publish(p) => info!("mqtt: rx publish on {:?}", p.topic),
                    other => info!("mqtt: event {:?}", other),
                }
            }
        }
    }
}
