//! Nova firmware skeleton: esp-hal + esp-rtos (Embassy) + esp-radio on the classic ESP32
//! (`openevse_wifi_v1`, default) and the ESP32-S3 (L2 emulation). Change `m1-firmware-integration`,
//! task 1.1: boots, logs and starts both cores; core 1 runs the control turn (task 3.1, design D4);
//! before it, the configuration records are read from `nvs` (task 2.3, design D7) and the control
//! turn is built from them; the `config` task then owns the flash (task 2.4, design D5, D8). The
//! HTTP server (task 5.1) answers the read-only routes; the rest of the domain glue (command path,
//! installer, supervision) comes with the later tasks.
#![no_std]
#![no_main]
#![deny(clippy::mem_forget)]

extern crate alloc;

mod ap_dhcp;
mod ap_dhcp_options;
mod ap_service;
mod assets;
mod auth;
mod board;
mod broker_certificate;
mod button;
mod command_path;
mod command_queue;
mod config_task;
mod console_path;
mod control;
mod controller_info;
mod controller_path;
mod cores;
mod energy_path;
mod events;
// `emu-console-uart0` is classic ESP32 only (build.rs).
#[cfg(feature = "emu-console-uart0")]
mod console;
#[cfg(feature = "fail-boot")]
mod fail_boot;
mod flash;
mod handover_note;
mod heap;
mod hold;
#[cfg(feature = "test-hooks")]
mod hooks;
mod http;
mod http_socket;
mod installer_path;
mod join;
mod logger;
mod mdns;
mod mqtt;
mod net;
mod ota;
mod pack_path;
mod rapi_link;
mod raw_lock;
mod reader_bus;
mod report_path;
mod reset_path;
mod restart;
mod revision;
mod rfid;
mod rfid_path;
mod rng;
mod scan;
mod schedule_path;
mod shared;
mod sntp;
mod stack;
mod status_led;
mod storage;
mod tls;
mod token_path;
mod validity;
mod watchdog;
mod wifi;

use alloc::boxed::Box;
use core::sync::atomic::Ordering;

use embassy_executor::Spawner;
use esp_backtrace as _;
use esp_hal::system::Stack;
use esp_hal::{
    Async,
    clock::CpuClock,
    timer::timg::TimerGroup,
    uart::{Config as UartConfig, Uart},
};
use esp_radio::wifi::{ControllerConfig, Interface, WifiController};
use log::{LevelFilter, info, warn};
use static_cell::StaticCell;

/// `<crate version>+<git hash>` and the build time (build.rs, task 1.5).
const NOVA_VERSION: &str = env!("NOVA_VERSION");
const BUILD_UNIX_S: &str = env!("BUILD_UNIX_S");

// Required by the ESP-IDF bootloader; also what OTA validation and `espflash` look for. The
// descriptor carries our version (a function of the commit) and the bootloader crate's build time,
// which follows `SOURCE_DATE_EPOCH` (build.sh sets it to the commit time).
esp_bootloader_esp_idf::esp_app_desc!(
    env!("NOVA_VERSION"),
    env!("CARGO_PKG_NAME"),
    esp_bootloader_esp_idf::BUILD_TIME,
    esp_bootloader_esp_idf::BUILD_DATE,
    esp_bootloader_esp_idf::ESP_IDF_COMPATIBLE_VERSION,
    esp_bootloader_esp_idf::MMU_PAGE_SIZE,
    0,
    u16::MAX,
    esp_bootloader_esp_idf::SECURE_VERSION
);

/// Called by esp-backtrace after it printed the panic (nothing on esp32, see `Cargo.toml`): reset
/// so a hang never needs a power cycle (the comms-loss design relies on fast recovery).
#[unsafe(no_mangle)]
pub extern "Rust" fn custom_halt() -> ! {
    esp_hal::system::software_reset()
}

/// Core 1 stack (design D14: 8 KB, high-water <= 50 %), taken from the heap when the dual layout
/// starts core 1 (task 5.12), so the single layout does not hold it in `.bss`. High-water is logged
/// every 10 s.
const CORE1_STACK_BYTES: usize = 8192;
static CONTROL_EXECUTOR: StaticCell<esp_rtos::embassy::Executor> = StaticCell::new();
static RAPI_RX_PIPE: StaticCell<rapi_link::RxPipe> = StaticCell::new();

/// Hold core 0 back until core 1 has mapped GPIO1 to UART1 (design D9), at most `RAPI_UART_WAIT_MS`:
/// a core 1 that never gets there must not keep the unit off the network for ever. Returns whether
/// the control turn got there.
async fn wait_for_rapi_uart() -> bool {
    const RAPI_UART_WAIT_MS: u64 = 1000;
    const STEP_MS: u64 = 5;
    for _ in 0..RAPI_UART_WAIT_MS / STEP_MS {
        if rapi_link::UART_READY.load(Ordering::Acquire) {
            return true;
        }
        embassy_time::Timer::after(embassy_time::Duration::from_millis(STEP_MS)).await;
    }
    let ready = rapi_link::UART_READY.load(Ordering::Acquire);
    if !ready {
        warn!(
            "rapi: UART not ready after {} ms, starting the radio anyway",
            RAPI_UART_WAIT_MS
        );
    }
    ready
}

/// The control turn (design D4): the `uart_rx` and `control` tasks on an executor of their own, on
/// core 1 or in the single-core control thread (`cores`). Never returns.
fn run_control(
    rapi_uart: Uart<'static, Async>,
    charger: &'static mut evse_core::charger::Charger,
) -> ! {
    rapi_link::UART_READY.store(true, Ordering::Release);
    let (rapi_rx, rapi_tx) = rapi_uart.split();
    let rx_pipe = RAPI_RX_PIPE.init(rapi_link::RxPipe::new());
    CONTROL_EXECUTOR
        .init(esp_rtos::embassy::Executor::new())
        .run(|spawner| {
            spawner.spawn(rapi_link::uart_rx_task(rapi_rx, rx_pipe).expect("uart_rx task"));
            spawner.spawn(control::control_task(charger, rapi_tx, rx_pipe).expect("control task"));
        })
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    // First, so that no other boot finds the note, even if this one crashes further down.
    let note = handover_note::take();
    // Bench 2026-12-09 (task 1.6): after an OTA from another firmware the APP CPU runs when the
    // application starts, and it is not ours. Since esp-hal 1.3.0 the first thing `esp_hal::init`
    // does is gate its clock (`soc::esp32::pre_init`, against ROM code left running after a
    // debugger reset), so it is already stopped here; the RTC stall below is kept so that only
    // `start_second_core` can run it again (it resets it through DPORT and clears the stall on
    // v3.0+ chips; esp-hal 1.3.0 no longer refuses with `CoreAlreadyRunning` there). Older chips
    // leave it gated and stalled for good (errata CPU-3.10, `cores`, design D16): a stopped CPU
    // makes no bus access. Through the registers, as esp-hal 1.2.3's `park_core` did: since 1.3.0
    // that parks over IPC and ignores a core `CpuControl` did not start (task 1.9).
    // Classic chip only: on esp32s3 under esp-emu a core parked like this never runs again (L2).
    // SAFETY: nothing of ours runs on the APP CPU yet, and the core is not the one running this.
    #[cfg(feature = "esp32")]
    unsafe {
        cores::rtc_stall_app_cpu(true)
    };
    // The logger first: it only buffers until the drain task exists, so the messages of the stack
    // painting and the heap setup are not lost.
    logger::init(LevelFilter::Info);
    stack::paint();
    heap::init();

    // Console log UART (never the RAPI UART on the classic ESP32 board, never UART0 on esp32
    // hardware images: design D9). The emulator image has no UART driver: its console is the
    // blocking ROM writer of `console.rs` on UART0 (esp-emu captures only UART0), and RAPI moves
    // to GPIO17/18 below.
    #[cfg(not(feature = "emu-console-uart0"))]
    {
        #[cfg(feature = "esp32")]
        let (uart, pin) = (peripherals.UART2, peripherals.GPIO16);
        #[cfg(feature = "esp32s3")]
        let (uart, pin) = (peripherals.UART0, peripherals.GPIO43);
        #[cfg_attr(not(feature = "test-hooks"), allow(unused_mut))]
        let mut log_tx =
            esp_hal::uart::UartTx::new(uart, UartConfig::default().with_baudrate(board::LOG_BAUD))
                .expect("log uart config")
                .with_tx(pin);
        #[cfg(feature = "test-hooks")]
        note.log_words(&mut log_tx);
        spawner.spawn(logger::drain_task(log_tx.into_async()).expect("log task"));
    }

    info!("nova-esp32 {} built {}", NOVA_VERSION, BUILD_UNIX_S);
    watchdog::log_reset_cause();
    heap::log("start");

    #[cfg_attr(feature = "emu-console-uart0", allow(unused_mut))]
    let mut timg0 = TimerGroup::new(peripherals.TIMG0);
    #[cfg(not(feature = "emu-console-uart0"))]
    watchdog::arm_for_boot(&mut timg0.wdt);
    esp_rtos::start(timg0.timer0);
    heap::log("rtos-started");

    // Configuration storage before core 1 starts (design D2): the first-boot format and the boot
    // reads need no parking. Then the `Charger` and the installer `Applier` from that one state,
    // and the manager to its core-0 owner; the `config` task takes the map over below.
    let storage::Storage {
        map,
        history,
        certificate,
        packs,
        config,
        own_seq,
    } = storage::boot(peripherals.FLASH, storage::device_id()).await;
    heap::log("storage-loaded");
    // The hand-over of the run before this one, judged before the `Charger` exists and before any
    // RAPI frame can be written (change `m2-pause-across-restart`, design D6).
    let hint = handover_note::judge(note, own_seq);
    let charger = control::build(config, hint);
    config_task::install(config);
    // Boxed before core 1 starts: core 1 publishes the controller's version strings into it.
    controller_info::init();
    // The scan's and the join's hand-offs between the HTTP handlers and the `wifi` task, boxed on
    // the heap too.
    scan::init();
    join::init();

    // Core layout (design D2; errata CPU-3.10, `cores`): the control turn runs on core 1 with its own
    // executor so a Wi-Fi reconnect on core 0 cannot delay it, or, on ESP32 chips older than v3.0,
    // in a top-priority thread of its own on core 0. The UART is created on the core that runs the
    // control turn, so its interrupt is enabled there (esp-hal enables interrupts on the core that
    // calls `into_async`).
    let layout = cores::layout();
    info!(
        "cores: {:?} (chip revision {:?})",
        layout,
        esp_hal::efuse::chip_revision()
    );
    // `FROM_CPU_INTR0` and `FROM_CPU_INTR1` belong to esp-hal since 1.3.0 (its IPC and context
    // switches); `FROM_CPU_INTR2` stays ours, for the flash hold (task 1.9).
    let (rapi_uart1, cpu_ctrl, hold_intr) = (
        peripherals.UART1,
        peripherals.CPU_CTRL,
        peripherals.FROM_CPU_INTR2,
    );
    #[cfg(all(feature = "esp32", not(feature = "emu-console-uart0")))]
    let (rapi_tx_pin, rapi_rx_pin) = (peripherals.GPIO1, peripherals.GPIO3);
    #[cfg(any(feature = "esp32s3", feature = "emu-console-uart0"))]
    let (rapi_tx_pin, rapi_rx_pin) = (peripherals.GPIO17, peripherals.GPIO18);
    // See board.rs for the pins.
    let rapi_uart = move || {
        Uart::new(
            rapi_uart1,
            UartConfig::default().with_baudrate(board::RAPI_BAUD),
        )
        .expect("rapi uart config")
        .with_tx(rapi_tx_pin)
        .with_rx(rapi_rx_pin)
        .into_async()
    };
    match layout {
        cores::Layout::Dual => {
            // Leaked: core 1 runs on it for the life of the firmware. Written in place as an
            // uninitialised `Stack` (a `MaybeUninit` byte array), so no 8 KB value passes through
            // this stack.
            let core1_stack: &'static mut Stack<CORE1_STACK_BYTES> =
                Box::leak(Box::write(Box::new_uninit(), Stack::new()));
            stack::paint_core1((&raw mut *core1_stack).cast::<u8>(), CORE1_STACK_BYTES);
            esp_rtos::start_second_core(cpu_ctrl, core1_stack, move || {
                // Bound on core 1, before anything can ask for a flash hold (design D7).
                hold::arm(hold_intr);
                run_control(rapi_uart(), charger)
            });
        }
        cores::Layout::Single => {
            cores::start_control_thread(move || run_control(rapi_uart(), charger))
        }
    }
    heap::log("control-started");
    // The firmware update's mailbox (change `m1-ota`, task 3.2): the upload route and the
    // `config` task, both on core 0.
    let ota_mailbox = ota::init();
    // The language packs (change `m6-language-packs`): the requests and the `config` task, core 0 too.
    let packs = pack_path::init(packs);
    let languages = packs.place();
    spawner.spawn(
        config_task::config_task(map, history, certificate, ota_mailbox, packs)
            .expect("config task"),
    );
    spawner.spawn(restart::restart_task().expect("restart task"));
    spawner.spawn(installer_path::installer_submit_task().expect("installer submit task"));
    let control_running = wait_for_rapi_uart().await;
    // The ROM's RAM is dead once the control turn runs (task 5.12); classic chip only.
    #[cfg(feature = "esp32")]
    {
        heap::reclaim_rom_ram(layout, control_running);
        heap::log("rom-reclaimed");
    }
    #[cfg(not(feature = "esp32"))]
    let _ = control_running;

    // The status LEDs (`m4-status-led`): their start test runs once `main` waits, after the radio
    // is up and long before the image is marked valid. Only the hardware release image gives them
    // GPIO17 (`board`).
    #[cfg(led_driver)]
    let led_hardware = status_led::Hardware {
        rmt: peripherals.RMT,
        blocks: (
            peripherals.RMT_CH0,
            peripherals.RMT_CH1,
            peripherals.RMT_CH2,
            peripherals.RMT_CH3,
            peripherals.RMT_CH4,
            peripherals.RMT_CH5,
        ),
        pin: peripherals.GPIO17,
    };
    #[cfg(not(led_driver))]
    let led_hardware = status_led::Hardware;
    spawner.spawn(status_led::led_task(led_hardware).expect("led task"));
    // The badge reader (`m4-rfid`): the PN532 in the images that own GPIO21 and GPIO22 (`board`), a
    // simulated reader or none in the others.
    #[cfg(rfid_driver)]
    let rfid_hardware = rfid::Hardware {
        i2c: peripherals.I2C0,
        sda: peripherals.GPIO21,
        scl: peripherals.GPIO22,
    };
    #[cfg(not(rfid_driver))]
    let rfid_hardware = rfid::Hardware;
    spawner.spawn(rfid::rfid_task(rfid_hardware).expect("rfid task"));
    // The board's button (`m4-physical-recovery`): GPIO0, or in the other images nothing but a
    // test image's simulated level.
    #[cfg(button_driver)]
    let button_hardware = button::Hardware {
        pin: peripherals.GPIO0,
    };
    #[cfg(not(button_driver))]
    let button_hardware = button::Hardware;
    spawner.spawn(button::button_task(button_hardware).expect("button task"));

    // The TRNG source is kept for the life of the firmware (esp32s3; none on the classic chip, whose
    // ADC2 the radio needs); draws wait for the radio (task 4.5, design D13): the network seed and
    // the SNTP nonce below, the session tokens and PIN salts later.
    #[cfg(feature = "esp32s3")]
    rng::init(peripherals.RNG, peripherals.ADC1);
    #[cfg(feature = "esp32")]
    rng::init();
    #[cfg(feature = "test-hooks")]
    rng::probe_before_radio();

    // Wi-Fi: controller + the station and access-point interfaces. The `wifi` task (task 4.1)
    // brings the station or the provisioning access point up from the stored records; each
    // interface has its embassy-net stack, the access point a DHCP server (task 5.1, design D10),
    // and the HTTP server runs on both (design D12).
    // A radio or heap failure must not panic: the reset loop would also take the RAPI link on
    // core 1 down with it. Without the radio the unit has no network and the link keeps running.
    spawner.spawn(heap::heap_task().expect("heap task"));
    #[cfg(feature = "fail-boot")]
    spawner.spawn(fail_boot::fail_boot_task().expect("fail-boot task"));
    // esp-radio 1.0.0-rc.0 raised the default queues to 32 RX frames and 32 TX frames in flight
    // (ESP-IDF's): each queued frame holds a 1.6 KB driver buffer from the heap, so a burst of
    // broadcast frames could take about 50 KB of the classic chip's heap, which the HTTP floor
    // (D12) and the map's read cache (D7) share. Nova keeps the queues it was measured with
    // (beta.1's 5 and 3, design D14, task 1.9); its TCP windows are below one segment (1 KB
    // socket buffers), so the larger queues would gain nothing. The country stays the new default,
    // "01" with IEEE 802.11d, as in ESP-IDF and upstream (design D10).
    let radio_config = ControllerConfig::default()
        .with_rx_queue_size(5)
        .with_tx_queue_size(3);
    match WifiController::new(peripherals.WIFI, radio_config) {
        Ok(controller) => {
            // esp-radio has registered its entropy source: draws are allowed (task 4.5).
            rng::radio_started();
            let mut seeds = [0u8; 16];
            // The station stack, for the `wifi` task's join (its address).
            let mut sta = None;
            match rng::fill(rng::Purpose::NetSeed, &mut seeds) {
                Ok(()) => {
                    let (sta_seed, ap_seed) = seeds.split_at(8);
                    let (sta_stack, sta_runner) = net::sta_stack(
                        Interface::station(),
                        u64::from_le_bytes(sta_seed.try_into().unwrap_or_default()),
                    );
                    let (ap_stack, ap_runner) = net::ap_stack(
                        Interface::access_point(),
                        u64::from_le_bytes(ap_seed.try_into().unwrap_or_default()),
                    );
                    spawner.spawn(net::net_task(sta_runner).expect("net task"));
                    spawner.spawn(net::net_task(ap_runner).expect("ap net task"));
                    spawner.spawn(net::sta_watch_task(sta_stack).expect("sta watch task"));
                    spawner.spawn(sntp::sntp_task(sta_stack).expect("sntp task"));
                    spawner.spawn(mdns::mdns_task(sta_stack).expect("mdns task"));
                    spawner.spawn(ap_dhcp::ap_dhcp_task(ap_stack).expect("ap dhcp task"));
                    let app = http::init(sta_stack, ota_mailbox, languages);
                    // MQTT (`m2-mqtt-client`): idle, and holding no heap, until enabled and stored.
                    spawner.spawn(mqtt::mqtt_task(sta_stack, app.hostname()).expect("mqtt task"));
                    // The event stream's fan-out (task 5.8, design D6). Without a network nobody
                    // drains `EVENTS`, and core 1 drops what does not fit, as it always may.
                    spawner.spawn(events::events_task(app.hub()).expect("events task"));
                    for id in 0..net::STA_HTTP_TASKS {
                        spawner.spawn(http::sta_task(id, sta_stack, app).expect("http task"));
                    }
                    for id in 0..net::AP_HTTP_TASKS {
                        spawner.spawn(http::ap_task(id, ap_stack, app).expect("ap http task"));
                    }
                    sta = Some(sta_stack);
                }
                // Not reachable after `radio_started`; without a seed there is no stack.
                Err(_) => warn!("net: no random seed, the network stacks are not started"),
            }
            spawner.spawn(wifi::wifi_task(controller, sta).expect("wifi task"));
        }
        Err(e) => warn!(
            "wifi: controller init failed, running without a network: {:?}",
            e
        ),
    }
    heap::log("all-spawned");

    // Everything else runs in tasks; the main task feeds the watchdog (design D9), from the timer
    // group esp-rtos already took timer 0 of.
    watchdog::supervise(timg0.wdt).await
}
