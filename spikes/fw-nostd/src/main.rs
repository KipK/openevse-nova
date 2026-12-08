//! M0 runtime spike, no_std flavour: esp-hal + esp-rtos (Embassy) + esp-radio. Disposable.
//! Feature list: design D6. Targets: classic ESP32 (default, hardware) / ESP32-S3 (L2 emulation).
#![no_std]
#![no_main]
#![deny(clippy::mem_forget)]

extern crate alloc;

mod ap_dhcp;
mod board;
mod heap;
mod http;
mod logger;
mod mdns;
mod mqtt;
mod net;
mod ota;
mod rapi_link;
mod stack;
#[cfg(feature = "tls")]
mod tls;
mod wifi;

use embassy_executor::Spawner;
use esp_backtrace as _;
use esp_hal::{
    clock::CpuClock,
    timer::timg::TimerGroup,
    uart::{Config as UartConfig, Uart, UartTx},
};
use esp_radio::wifi::{ControllerConfig, Interface, WifiController};
use log::{LevelFilter, info};

// Required by the ESP-IDF bootloader; also what OTA validation and `espflash` look for.
esp_bootloader_esp_idf::esp_app_desc!();

/// Called by esp-backtrace after it printed the panic: reset so a hang never needs a power
/// cycle (the comms-loss design relies on fast recovery).
#[unsafe(no_mangle)]
pub extern "Rust" fn custom_halt() -> ! {
    esp_hal::system::software_reset()
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    stack::paint();
    heap::init();

    // Console log UART (never the RAPI UART on the classic ESP32 board).
    #[cfg(feature = "esp32")]
    let log_tx = UartTx::new(
        peripherals.UART2,
        esp_hal::uart::Config::default().with_baudrate(board::LOG_BAUD),
    )
    .expect("log uart config")
    .with_tx(peripherals.GPIO16)
    .into_async();
    #[cfg(feature = "esp32s3")]
    let log_tx = UartTx::new(
        peripherals.UART0,
        esp_hal::uart::Config::default().with_baudrate(board::LOG_BAUD),
    )
    .expect("log uart config")
    .with_tx(peripherals.GPIO43)
    .into_async();
    logger::init(LevelFilter::Info);
    spawner.spawn(logger::drain_task(log_tx).expect("log task"));

    info!(
        "fw-nostd {} boot: esp-hal + esp-rtos + esp-radio",
        http::version()
    );
    heap::log("start");

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);
    heap::log("rtos-started");

    // RAPI on UART1 (see board.rs for the pins).
    #[cfg(feature = "esp32")]
    let (rapi_tx_pin, rapi_rx_pin) = (peripherals.GPIO1, peripherals.GPIO3);
    #[cfg(feature = "esp32s3")]
    let (rapi_tx_pin, rapi_rx_pin) = (peripherals.GPIO17, peripherals.GPIO18);
    let rapi_uart = Uart::new(
        peripherals.UART1,
        UartConfig::default().with_baudrate(board::RAPI_BAUD),
    )
    .expect("rapi uart config")
    .with_tx(rapi_tx_pin)
    .with_rx(rapi_rx_pin)
    .into_async();
    let (rapi_rx, rapi_tx) = rapi_uart.split();
    spawner.spawn(rapi_link::rx_task(rapi_rx).expect("rapi rx task"));
    spawner.spawn(rapi_link::poll_task(rapi_tx).expect("rapi poll task"));

    // Entropy for TLS and network seeds.
    #[cfg(feature = "tls")]
    let trng = tls::trng(esp_hal::rng::TrngSource::new(
        peripherals.RNG,
        peripherals.ADC1,
    ));
    let rng = esp_hal::rng::Rng::new();
    let seed = (u64::from(rng.random()) << 32) | u64::from(rng.random());

    // Wi-Fi: controller + the two interfaces (STA, AP).
    let controller = WifiController::new(peripherals.WIFI, ControllerConfig::default())
        .expect("wifi controller");
    let (sta_stack, sta_runner) = net::sta_stack(Interface::station(), seed);
    let (ap_stack, ap_runner) = net::ap_stack(Interface::access_point(), seed ^ 0x5555);
    spawner.spawn(net::net_task(sta_runner).expect("net task"));
    spawner.spawn(net::net_task(ap_runner).expect("net task"));
    spawner.spawn(net::sta_watch_task(sta_stack).expect("sta watch task"));
    spawner.spawn(wifi::wifi_task(controller).expect("wifi task"));
    heap::log("wifi-up");

    // Services.
    spawner.spawn(ap_dhcp::ap_dhcp_task(ap_stack).expect("ap dhcp task"));
    for id in 0..2 {
        spawner.spawn(http::web_task(id, sta_stack).expect("http sta task"));
        spawner.spawn(http::web_task(id + 2, ap_stack).expect("http ap task"));
    }
    spawner.spawn(mqtt::mqtt_task(sta_stack).expect("mqtt task"));
    spawner.spawn(mdns::mdns_task(sta_stack).expect("mdns task"));
    #[cfg(feature = "tls")]
    spawner.spawn(tls::tls_task(sta_stack, trng).expect("tls task"));
    let flash = esp_storage::FlashStorage::new(peripherals.FLASH);
    spawner.spawn(ota::ota_task(flash).expect("ota task"));
    spawner.spawn(heap::heap_task().expect("heap task"));

    heap::log("all-spawned");
    // Everything runs in tasks; park the main task.
    loop {
        embassy_time::Timer::after(embassy_time::Duration::from_secs(3600)).await;
    }
}
