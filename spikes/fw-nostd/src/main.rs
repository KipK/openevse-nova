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
#[cfg(feature = "pin-bench")]
mod pin_bench;
mod rapi_link;
mod stack;
#[cfg(feature = "tls")]
mod tls;
mod wifi;

use embassy_executor::Spawner;
use esp_backtrace as _;
use esp_hal::system::Stack;
use esp_hal::{
    clock::CpuClock,
    timer::timg::TimerGroup,
    uart::{Config as UartConfig, Uart, UartTx},
};
use esp_radio::wifi::{ControllerConfig, Interface, WifiController};
use log::{LevelFilter, info};
use static_cell::{ConstStaticCell, StaticCell};

// Required by the ESP-IDF bootloader; also what OTA validation and `espflash` look for.
esp_bootloader_esp_idf::esp_app_desc!();

/// Called by esp-backtrace after it printed the panic: reset so a hang never needs a power
/// cycle (the comms-loss design relies on fast recovery).
#[unsafe(no_mangle)]
pub extern "Rust" fn custom_halt() -> ! {
    esp_hal::system::software_reset()
}

/// Core 1 stack: RAPI rx/poll tasks plus the logger's line buffer. High-water is logged every 10 s.
const CORE1_STACK_BYTES: usize = 6144;
static CORE1_STACK: ConstStaticCell<Stack<CORE1_STACK_BYTES>> = ConstStaticCell::new(Stack::new());
static CORE1_EXECUTOR: StaticCell<esp_rtos::embassy::Executor> = StaticCell::new();

/// RAPI UART config. `emu-rx-threshold-1` (classic ESP32 only, L2 emulator image, never for hardware)
/// delivers every received byte at once: esp-emu does not emulate the RX-timeout interrupt on the
/// classic chip (audit-m0 section 4.2), so bytes below the FIFO-full threshold (default 120) would
/// never wake the reader.
fn rapi_uart_config() -> UartConfig {
    let cfg = UartConfig::default().with_baudrate(board::RAPI_BAUD);
    #[cfg(all(feature = "esp32", feature = "emu-rx-threshold-1"))]
    let cfg = cfg.with_rx(esp_hal::uart::RxConfig::default().with_fifo_full_threshold(1));
    cfg
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    stack::paint();
    heap::init();

    // Console log UART (never the RAPI UART on the classic ESP32 board).
    // `pin-bench` on the classic chip logs on UART0 (GPIO1) because esp-emu only maps UART0 to
    // its console; the RAPI pins move to GPIO17/18 below. L2 bench image only, not the board map.
    #[cfg(all(
        feature = "esp32",
        any(feature = "pin-bench", feature = "emu-console-uart0")
    ))]
    let log_tx = UartTx::new(
        peripherals.UART0,
        esp_hal::uart::Config::default().with_baudrate(board::LOG_BAUD),
    )
    .expect("log uart config")
    .with_tx(peripherals.GPIO1)
    .into_async();
    #[cfg(all(
        feature = "esp32",
        not(any(feature = "pin-bench", feature = "emu-console-uart0"))
    ))]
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

    // Task 4.2: time the PIN verifier before anything else runs, then let the log drain flush.
    #[cfg(feature = "pin-bench")]
    {
        pin_bench::run_all();
        embassy_time::Timer::after(embassy_time::Duration::from_millis(500)).await;
    }

    // Dual-core layout (D6): the RAPI link runs on core 1 with its own executor so a TLS
    // handshake or a Wi-Fi reconnect on core 0 cannot delay it. The UART is created on core 1 so
    // its interrupt is enabled there (esp-hal enables interrupts on the core that calls `into_async`).
    let core1_stack = CORE1_STACK.take();
    stack::paint_core1((&raw mut *core1_stack).cast::<u8>(), CORE1_STACK_BYTES);
    #[cfg_attr(feature = "esp32s3", allow(unused_mut))]
    let (rapi_uart1, mut cpu_ctrl, intr1) = (
        peripherals.UART1,
        peripherals.CPU_CTRL,
        peripherals.FROM_CPU_INTR1,
    );
    // Bench 2026-12-09: after an upstream OTA the APP CPU is clock-enabled and not stalled at
    // entry, so esp-hal reports `CoreAlreadyRunning` and esp-rtos panics. Park it first.
    // SAFETY: nothing of ours runs on the APP CPU yet; `start_second_core` restarts it.
    // Classic chip only: on esp32s3 under esp-emu core 1 then never runs (L2 smoke, e0177b1).
    #[cfg(feature = "esp32")]
    unsafe {
        esp_hal::system::CpuControl::new(cpu_ctrl.reborrow())
            .park_core(esp_hal::system::Cpu::AppCpu);
    }
    #[cfg(all(
        feature = "esp32",
        not(any(feature = "pin-bench", feature = "emu-console-uart0"))
    ))]
    let (rapi_tx_pin, rapi_rx_pin) = (peripherals.GPIO1, peripherals.GPIO3);
    #[cfg(all(
        feature = "esp32",
        any(feature = "pin-bench", feature = "emu-console-uart0")
    ))]
    let (rapi_tx_pin, rapi_rx_pin) = (peripherals.GPIO17, peripherals.GPIO18);
    #[cfg(feature = "esp32s3")]
    let (rapi_tx_pin, rapi_rx_pin) = (peripherals.GPIO17, peripherals.GPIO18);
    esp_rtos::start_second_core(cpu_ctrl, intr1, core1_stack, move || {
        // See board.rs for the pins.
        let rapi_uart = Uart::new(rapi_uart1, rapi_uart_config())
            .expect("rapi uart config")
            .with_tx(rapi_tx_pin)
            .with_rx(rapi_rx_pin)
            .into_async();
        let (rapi_rx, rapi_tx) = rapi_uart.split();
        CORE1_EXECUTOR
            .init(esp_rtos::embassy::Executor::new())
            .run(|spawner| {
                spawner.spawn(rapi_link::rx_task(rapi_rx).expect("rapi rx task"));
                spawner.spawn(rapi_link::poll_task(rapi_tx).expect("rapi poll task"));
            })
    });
    heap::log("core1-started");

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
    // Bench 2026-12-09: the default multi-core strategy refuses every write while core 1 runs
    // (`OtherCoreRunning`, OTA confirm failed on hardware). Spike only: park core 1 per write.
    #[cfg(feature = "esp32")]
    let flash = esp_storage::FlashStorage::new(peripherals.FLASH).multicore_auto_park();
    // esp32s3 is only run under esp-emu, where a parked core 1 never runs again (L2 smoke).
    #[cfg(feature = "esp32s3")]
    let flash = esp_storage::FlashStorage::new(peripherals.FLASH);
    spawner.spawn(ota::ota_task(flash).expect("ota task"));
    spawner.spawn(heap::heap_task().expect("heap task"));

    heap::log("all-spawned");
    // Everything runs in tasks; park the main task.
    loop {
        embassy_time::Timer::after(embassy_time::Duration::from_secs(3600)).await;
    }
}
