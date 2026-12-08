//! MQTT pub/sub without TLS to a LAN broker (D6). Topics: `nova/spike/#`.
use crate::{diag, ota_app, state};
use embedded_svc::mqtt::client::{EventPayload, QoS};
use esp_idf_svc::mqtt::client::{EspMqttClient, MqttClientConfiguration};
use log::{info, warn};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TOPIC_CMD: &str = "nova/spike/cmd/#";
const TOPIC_STATUS: &str = "nova/spike/status";
const TOPIC_ECHO: &str = "nova/spike/echo";

pub fn spawn(host: &'static str) -> anyhow::Result<()> {
    let url = format!("mqtt://{host}:1883");
    let conf = MqttClientConfiguration {
        client_id: Some("nova-spike-std"),
        keep_alive_interval: Some(Duration::from_secs(30)),
        reconnect_timeout: Some(Duration::from_secs(5)),
        task_stack: 5120,
        buffer_size: 1024,
        out_buffer_size: 512,
        ..Default::default()
    };
    let (client, mut conn) = EspMqttClient::new(&url, &conf)?;
    let client = Arc::new(Mutex::new(client));

    // Event pump: owns subscription and the command handler.
    let c = client.clone();
    std::thread::Builder::new()
        .name("mqtt-ev".into())
        .stack_size(5120)
        .spawn(move || {
            while let Ok(event) = conn.next() {
                match event.payload() {
                    EventPayload::Connected(_) => {
                        info!("mqtt: connected");
                        state::MQTT_UP.store(true, Ordering::Relaxed);
                        if let Ok(mut c) = c.lock() {
                            if let Err(e) = c.subscribe(TOPIC_CMD, QoS::AtLeastOnce) {
                                warn!("mqtt: subscribe failed: {e:?}");
                            }
                        }
                    }
                    EventPayload::Disconnected => {
                        warn!("mqtt: disconnected");
                        state::MQTT_UP.store(false, Ordering::Relaxed);
                    }
                    EventPayload::Received { topic, data, .. } => {
                        let topic = topic.unwrap_or("");
                        info!("mqtt: rx {topic} ({} bytes)", data.len());
                        if topic.ends_with("/ota") {
                            let url = String::from_utf8_lossy(data);
                            info!(
                                "mqtt: ota request, started={}",
                                ota_app::start_from_url(url.trim())
                            );
                        } else if let Ok(mut c) = c.lock() {
                            let _ = c.enqueue(TOPIC_ECHO, QoS::AtMostOnce, false, data);
                        }
                    }
                    EventPayload::Error(e) => warn!("mqtt: error {e:?}"),
                    _ => {}
                }
            }
            warn!("mqtt: event loop ended");
        })?;

    // Publisher.
    std::thread::Builder::new()
        .name("mqtt-pub".into())
        .stack_size(3072)
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(10));
            if !state::MQTT_UP.load(Ordering::Relaxed) {
                continue;
            }
            let msg = format!(
                "{{\"uptime_ms\":{},\"rapi_rx_lines\":{}}}",
                diag::uptime_ms(),
                state::RAPI_RX_LINES.load(Ordering::Relaxed)
            );
            if let Ok(mut c) = client.lock() {
                if let Err(e) = c.enqueue(TOPIC_STATUS, QoS::AtMostOnce, false, msg.as_bytes()) {
                    warn!("mqtt: publish failed: {e:?}");
                }
            }
        })?;
    Ok(())
}
