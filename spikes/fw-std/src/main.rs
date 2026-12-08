//! M0 runtime spike, ESP-IDF std variant (design D6). Disposable: nothing here is product code.
//! Feature list: Wi-Fi STA + reconnect, AP fallback, HTTP + WS echo, MQTT, one TLS GET, mDNS,
//! UART1 RAPI round-trip ($GV/$GS/$GG), OTA by upload (POST /update) with rollback, periodic heap log.
mod creds;
mod diag;
mod mqtt_app;
mod net;
mod ota_app;
mod rapi_link;
mod state;
mod tls_probe;
mod web;

use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::peripherals::Peripherals;
use esp_idf_svc::mdns::EspMdns;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use log::{info, warn};
use std::time::Duration;

const HOSTNAME: &str = "nova-spike-std";
/// Overridable at build time: `NOVA_TLS_URL=https://host/path cargo build ...`
const TLS_URL: &str = match option_env!("NOVA_TLS_URL") {
    Some(u) => u,
    None => "https://example.com/",
};

fn main() -> anyhow::Result<()> {
    esp_idf_svc::sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();
    info!("fw-std spike {} starting", env!("CARGO_PKG_VERSION"));
    diag::log_heap("start");
    diag::log_stack("main");
    ota_app::log_boot_state();

    // Deliberately failing image for the rollback test: dies before mark-valid.
    #[cfg(feature = "fail-boot")]
    {
        warn!("fail-boot: panicking on purpose before mark-valid");
        std::thread::sleep(Duration::from_secs(2));
        panic!("fail-boot feature: rollback test image");
    }

    let peripherals = Peripherals::take()?;
    let sysloop = EspSystemEventLoop::take()?;
    let nvs_part = EspDefaultNvsPartition::take()?;
    let nvs = creds::open(nvs_part.clone())?;

    // RAPI first: the link must not depend on the network.
    rapi_link::spawn(peripherals.uart1, peripherals.pins)?;

    let mut wifi = net::Wifi::start(peripherals.modem, sysloop, nvs_part, &nvs)?;
    let _server = web::start(nvs.clone())?;

    let mut mdns = EspMdns::take()?;
    mdns.set_hostname(HOSTNAME)?;
    mdns.set_instance_name("Nova spike (std)")?;
    mdns.add_service(None, "_http", "_tcp", 80, &[("fw", "nova-spike-std")])?;
    info!("mdns: announcing {HOSTNAME}.local");

    match option_env!("NOVA_MQTT_HOST") {
        Some(host) => mqtt_app::spawn(host)?,
        None => warn!("mqtt: NOVA_MQTT_HOST not set at build time, MQTT disabled"),
    }
    tls_probe::spawn(TLS_URL)?;
    ota_app::spawn_mark_valid()?;
    diag::spawn_periodic(10)?;
    diag::log_heap("all-started");

    // Main task doubles as the Wi-Fi supervisor (reconnect, AP fallback).
    loop {
        wifi.poll();
        std::thread::sleep(Duration::from_secs(1));
    }
}
