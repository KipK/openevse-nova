//! MQTT pub/sub without TLS to a LAN broker (D6). Topics: `nova/spike/#`.
use crate::{diag, ota_app, state};
use embedded_svc::mqtt::client::{EventPayload, QoS};
use esp_idf_svc::mqtt::client::{EspMqttClient, MqttClientConfiguration};
use log::{info, warn};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TOPIC_CMD: &str = "nova/spike/cmd/#";
const TOPIC_STATUS: &str = "nova/spike/status";
const TOPIC_ECHO: &str = "nova/spike/echo";

enum Action {
    Subscribe,
    Echo(Vec<u8>),
}

pub fn spawn(host: &'static str) -> anyhow::Result<()> {
    let url = format!("mqtt://{host}:1883");
    let conf = MqttClientConfiguration {
        client_id: Some("nova-spike-std"),
        // Optional broker credentials, build time only (never committed).
        username: option_env!("NOVA_MQTT_USER"),
        password: option_env!("NOVA_MQTT_PASS"),
        keep_alive_interval: Some(Duration::from_secs(30)),
        reconnect_timeout: Some(Duration::from_secs(5)),
        task_stack: 5120,
        buffer_size: 1024,
        out_buffer_size: 512,
        ..Default::default()
    };
    let (client, mut conn) = EspMqttClient::new(&url, &conf)?;
    let client = Arc::new(Mutex::new(client));
    let (tx, rx) = mpsc::channel::<Action>();

    // Event pump: command handler only.
    std::thread::Builder::new()
        .name("mqtt-ev".into())
        .stack_size(5120)
        .spawn(move || {
            while let Ok(event) = conn.next() {
                // esp-mqtt holds its API lock while an event is dispatched, and the event is only released by
                // the next `conn.next()`: calling subscribe/enqueue from this thread would deadlock.
                // The "mqtt-pub" thread performs them.
                match event.payload() {
                    EventPayload::Connected(_) => {
                        info!("mqtt: connected");
                        state::MQTT_UP.store(true, Ordering::Relaxed);
                        let _ = tx.send(Action::Subscribe);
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
                        } else {
                            let _ = tx.send(Action::Echo(data.to_vec()));
                        }
                    }
                    EventPayload::Error(e) => warn!("mqtt: error {e:?}"),
                    _ => {}
                }
            }
            warn!("mqtt: event loop ended");
        })?;

    // Subscribe / echo / periodic status, all outside the event pump (see above).
    std::thread::Builder::new()
        .name("mqtt-pub".into())
        .stack_size(4096)
        .spawn(move || loop {
            match rx.recv_timeout(Duration::from_secs(10)) {
                Ok(Action::Subscribe) => {
                    if let Ok(mut c) = client.lock() {
                        match c.subscribe(TOPIC_CMD, QoS::AtLeastOnce) {
                            Ok(_) => info!("mqtt: subscribed {TOPIC_CMD}"),
                            Err(e) => warn!("mqtt: subscribe failed: {e:?}"),
                        }
                    }
                }
                Ok(Action::Echo(data)) => {
                    if let Ok(mut c) = client.lock() {
                        let _ = c.enqueue(TOPIC_ECHO, QoS::AtMostOnce, false, &data);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if !state::MQTT_UP.load(Ordering::Relaxed) {
                        continue;
                    }
                    let msg = format!(
                        "{{\"uptime_ms\":{},\"rapi_rx_lines\":{}}}",
                        diag::uptime_ms(),
                        state::RAPI_RX_LINES.load(Ordering::Relaxed)
                    );
                    if let Ok(mut c) = client.lock() {
                        if let Err(e) =
                            c.enqueue(TOPIC_STATUS, QoS::AtMostOnce, false, msg.as_bytes())
                        {
                            warn!("mqtt: publish failed: {e:?}");
                        }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        })?;
    Ok(())
}
