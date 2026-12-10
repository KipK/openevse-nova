//! L3 stress image for ESP32 errata CPU-3.10 (spike 2026-12-10, owner's v1.0 bench board).
//!
//! CPU-3.10 (v0.0..v1.1): while one CPU reads 0x3FF0_0000..0x3FF1_EFFF (DPORT), a read of
//! 0x3FF4_0000..0x3FF7_FFFF by the other CPU may return wrong data. esp-hal 1.2.3 reads DPORT on
//! every interrupt dispatch and context switch, unguarded.
//!
//! Load, as Nova's layout: core 0 runs Wi-Fi (joins the AP given at build time, if any), an HTTP
//! server, a fast timer ticker and the console; core 1 (default build) or core 0 (`single`) runs
//! the RAPI-side pattern: polling the time and a UART1 RX on GPIO3 (listen only: no TX pin, so
//! nothing ever reaches the controller). Both cores run the same probe:
//! - `const`: reads of three space-B registers whose value never changes (TIMG0, RTC_CNTL and
//!   APB_CTRL DATE), compared with the values read at boot while one CPU ran. Any mismatch is a
//!   corrupted read: the errata itself.
//! - `t1`: TIMG1 timer 0, used by nobody else, at 1 MHz, read twice 20 us apart (CPU cycle count)
//!   with interrupts off: backwards, stale (no change) or off by more than 50 us.
//! - `inst`: the same with esp-hal's `Instant::now()` (TIMG0 LACT), the clock embassy-time uses:
//!   backwards, stale, or more than 1 s ahead. This one also counts esp-hal #6488 (a torn LACT read
//!   when the other core latches it at the same time, fixed in esp-hal 1.3.0), so `const` and `t1`
//!   are the errata evidence, `inst` the symptom Nova would see.
//!
//! Counters go to the console (UART2 TX on GPIO16, 115200 Bd) every 10 s and to `GET /` on port 80.
#![no_std]
#![no_main]
#![cfg_attr(feature = "phy-hook", feature(asm_experimental_arch))]
#![cfg_attr(feature = "emu-console", allow(dead_code, unused_imports))]

extern crate alloc;

use core::fmt::Write as _;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use embassy_executor::Spawner;
use embassy_net::{Runner, Stack, StackResources, tcp::TcpSocket};
use embassy_time::{Duration, Timer};
use esp_hal::{
    Async, Blocking,
    clock::CpuClock,
    timer::timg::TimerGroup,
    uart::{Config as UartConfig, UartRx, UartTx},
    xtensa_lx,
};
use esp_radio::wifi::{
    AuthenticationMethodConfig, Config, ControllerConfig, Interface, WifiController,
    sta::StationConfig,
};
use static_cell::StaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

const MODE: &str = if cfg!(feature = "single") {
    "single"
} else {
    "dual"
};
const SSID: Option<&str> = option_env!("NOVA_WIFI_SSID");
const PSK: Option<&str> = option_env!("NOVA_WIFI_PSK");

/// Space-B registers that never change (ESP32 TRM; offsets checked against the esp32 PAC 0.41).
const CONSTS: [usize; 3] = [
    0x3FF5_F0F8, // TIMG0 NTIMERS_DATE
    0x3FF4_813C, // RTC_CNTL DATE
    0x3FF6_607C, // APB_CTRL DATE
];
/// TIMG1 timer 0 registers.
const T1_CONFIG: usize = 0x3FF6_0000;
const T1_LO: usize = 0x3FF6_0004;
const T1_UPDATE: usize = 0x3FF6_000C;
const T1_LOAD_LO: usize = 0x3FF6_0018;
const T1_LOAD_HI: usize = 0x3FF6_001C;
const T1_LOAD: usize = 0x3FF6_0020;

const CPU_MHZ: u32 = 240;
const WINDOW_CYCLES: u32 = 20 * CPU_MHZ; // 20 us
const T1_TOLERANCE_US: u32 = 50;
const INST_JUMP_US: u64 = 1_000_000;
/// Probe iterations between two yields (about 15 ms).
const CHUNK: u32 = 500;

static REFS: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];

struct Probe {
    iter_100: AtomicU32,
    const_bad: AtomicU32,
    last_bad_addr: AtomicU32,
    last_bad_val: AtomicU32,
    t1_back: AtomicU32,
    t1_stale: AtomicU32,
    t1_off: AtomicU32,
    inst_back: AtomicU32,
    inst_stale: AtomicU32,
    inst_jump: AtomicU32,
}

impl Probe {
    const fn new() -> Self {
        Probe {
            iter_100: AtomicU32::new(0),
            const_bad: AtomicU32::new(0),
            last_bad_addr: AtomicU32::new(0),
            last_bad_val: AtomicU32::new(0),
            t1_back: AtomicU32::new(0),
            t1_stale: AtomicU32::new(0),
            t1_off: AtomicU32::new(0),
            inst_back: AtomicU32::new(0),
            inst_stale: AtomicU32::new(0),
            inst_jump: AtomicU32::new(0),
        }
    }
}

/// One per core (index = `Cpu::current()`).
static PROBES: [Probe; 2] = [Probe::new(), Probe::new()];
static UART1_RX_BYTES: AtomicU32 = AtomicU32::new(0);
static UART1_RX_ERRORS: AtomicU32 = AtomicU32::new(0);
static WIFI_UP: AtomicBool = AtomicBool::new(false);
static IP: AtomicU32 = AtomicU32::new(0);
static TICKS: AtomicU32 = AtomicU32::new(0);

fn rd(addr: usize) -> u32 {
    // SAFETY: fixed, always-mapped peripheral registers of the classic ESP32 (no side effect on read).
    unsafe { read_volatile(addr as *const u32) }
}

fn wr(addr: usize, v: u32) {
    // SAFETY: TIMG1 timer 0 is used by this image only.
    unsafe { write_volatile(addr as *mut u32, v) }
}

fn t1_now() -> u32 {
    wr(T1_UPDATE, 1);
    rd(T1_LO)
}

fn inst_now_us() -> u64 {
    esp_hal::time::Instant::now()
        .duration_since_epoch()
        .as_micros()
}

/// One probe chunk on the current core.
fn probe_chunk() {
    let p = &PROBES[esp_hal::system::Cpu::current() as usize];
    let refs = [
        REFS[0].load(Ordering::Relaxed),
        REFS[1].load(Ordering::Relaxed),
        REFS[2].load(Ordering::Relaxed),
    ];
    for _ in 0..CHUNK {
        for (addr, want) in CONSTS.iter().zip(refs) {
            let got = rd(*addr);
            if got != want {
                p.const_bad.fetch_add(1, Ordering::Relaxed);
                p.last_bad_addr.store(*addr as u32, Ordering::Relaxed);
                p.last_bad_val.store(got, Ordering::Relaxed);
            }
        }
        let (c0, t0, i0, c1, t1, i1) = xtensa_lx::interrupt::free(|| {
            let c0 = xtensa_lx::timer::get_cycle_count();
            let t0 = t1_now();
            let i0 = inst_now_us();
            while xtensa_lx::timer::get_cycle_count().wrapping_sub(c0) < WINDOW_CYCLES {}
            let c1 = xtensa_lx::timer::get_cycle_count();
            let t1 = t1_now();
            let i1 = inst_now_us();
            (c0, t0, i0, c1, t1, i1)
        });
        let expected_us = c1.wrapping_sub(c0) / CPU_MHZ;
        let dt = t1.wrapping_sub(t0);
        if dt == 0 {
            p.t1_stale.fetch_add(1, Ordering::Relaxed);
        } else if dt > u32::MAX / 2 {
            p.t1_back.fetch_add(1, Ordering::Relaxed);
        } else if dt.abs_diff(expected_us) > T1_TOLERANCE_US {
            p.t1_off.fetch_add(1, Ordering::Relaxed);
        }
        if i1 < i0 {
            p.inst_back.fetch_add(1, Ordering::Relaxed);
        } else if i1 == i0 {
            p.inst_stale.fetch_add(1, Ordering::Relaxed);
        } else if i1 - i0 > INST_JUMP_US {
            p.inst_jump.fetch_add(1, Ordering::Relaxed);
        }
    }
    p.iter_100.fetch_add(CHUNK / 100, Ordering::Relaxed);
}

/// A timer wait. On the emulator build it polls instead: under esp-emu 1.5.0 a classic-ESP32 task
/// waiting only on an Embassy timer is never woken (firmware/esp32 `control.rs`).
async fn pause(d: Duration) {
    #[cfg(not(feature = "emu-console"))]
    Timer::after(d).await;
    #[cfg(feature = "emu-console")]
    {
        let end = embassy_time::Instant::now() + d;
        while embassy_time::Instant::now() < end {
            embassy_futures::yield_now().await;
        }
    }
}

#[embassy_executor::task(pool_size = 2)]
async fn probe_task() -> ! {
    loop {
        probe_chunk();
        // A timer wait per chunk: alarm interrupt, cross-core wake and context switch, i.e. the
        // DPORT reads of esp-hal's dispatch and `raise` (issue #6922's core-1 load).
        pause(Duration::from_micros(50)).await;
    }
}

#[embassy_executor::task]
async fn uart1_rx_task(mut rx: UartRx<'static, Async>) -> ! {
    let mut buf = [0u8; 64];
    loop {
        match rx.read_async(&mut buf).await {
            Ok(n) => {
                UART1_RX_BYTES.fetch_add(n as u32, Ordering::Relaxed);
            }
            Err(_) => {
                UART1_RX_ERRORS.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// Core 0: a 100 us timer loop (time driver alarm interrupts and context switches on core 0).
#[embassy_executor::task]
async fn ticker_task() -> ! {
    loop {
        pause(Duration::from_micros(100)).await;
        TICKS.fetch_add(1, Ordering::Relaxed);
    }
}

fn report(out: &mut impl core::fmt::Write) {
    let up_s = inst_now_us() / 1_000_000;
    let rev = esp_hal::efuse::chip_revision();
    let ip = IP.load(Ordering::Relaxed).to_le_bytes();
    let _ = write!(
        out,
        "dport-stress mode={} rev=v{}.{} up={}s wifi={} ip={}.{}.{}.{} ticks={} uart1_rx={}/{}err\r\n",
        MODE,
        rev.major,
        rev.minor,
        up_s,
        if WIFI_UP.load(Ordering::Relaxed) {
            "up"
        } else {
            "down"
        },
        ip[0],
        ip[1],
        ip[2],
        ip[3],
        TICKS.load(Ordering::Relaxed),
        UART1_RX_BYTES.load(Ordering::Relaxed),
        UART1_RX_ERRORS.load(Ordering::Relaxed),
    );
    for (core, p) in PROBES.iter().enumerate() {
        let l = |a: &AtomicU32| a.load(Ordering::Relaxed);
        let _ = write!(
            out,
            "  core{} iter={}00 const_bad={} (last {:#010x}@{:#010x}) t1 back/stale/off={}/{}/{} inst back/stale/jump={}/{}/{}\r\n",
            core,
            l(&p.iter_100),
            l(&p.const_bad),
            l(&p.last_bad_val),
            l(&p.last_bad_addr),
            l(&p.t1_back),
            l(&p.t1_stale),
            l(&p.t1_off),
            l(&p.inst_back),
            l(&p.inst_stale),
            l(&p.inst_jump),
        );
    }
}

fn write_all(tx: &mut UartTx<'static, Blocking>, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        match tx.write(bytes) {
            Ok(n) => bytes = bytes.get(n..).unwrap_or(&[]),
            Err(_) => return,
        }
    }
}

#[embassy_executor::task]
async fn console_task(mut tx: UartTx<'static, Blocking>) -> ! {
    // Every 10 s (1 s on the emulator, which runs far slower than real time).
    let period = if cfg!(feature = "emu-console") { 1 } else { 10 };
    loop {
        let mut s = heapless::String::<640>::new();
        report(&mut s);
        write_all(&mut tx, s.as_bytes());
        pause(Duration::from_secs(period)).await;
    }
}

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, Interface>) -> ! {
    runner.run().await
}

#[embassy_executor::task]
async fn wifi_task(mut controller: WifiController<'static>) -> ! {
    let (Some(ssid), Some(psk)) = (SSID, PSK) else {
        loop {
            Timer::after(Duration::from_secs(3600)).await;
        }
    };
    let config = StationConfig::default()
        .with_ssid(ssid.try_into().unwrap_or_default())
        .with_authentication(AuthenticationMethodConfig::Wpa2Personal(
            psk.try_into().unwrap_or_default(),
        ));
    let _ = controller.set_config(&Config::Station(config));
    loop {
        if controller.connect_async().await.is_ok() {
            // The address arrives with DHCP; `http_task` notes it.
            WIFI_UP.store(true, Ordering::Relaxed);
            let _ = controller.wait_for_disconnect_async().await;
            WIFI_UP.store(false, Ordering::Relaxed);
        }
        Timer::after(Duration::from_secs(2)).await;
    }
}

#[embassy_executor::task]
async fn http_task(stack: Stack<'static>) -> ! {
    let mut rx = [0u8; 512];
    let mut tx = [0u8; 1024];
    loop {
        stack.wait_config_up().await;
        if let Some(cfg) = stack.config_v4() {
            IP.store(
                u32::from_le_bytes(cfg.address.address().octets()),
                Ordering::Relaxed,
            );
        }
        let mut sock = TcpSocket::new(stack, &mut rx, &mut tx);
        sock.set_timeout(Some(Duration::from_secs(5)));
        if sock.accept(80).await.is_err() {
            continue;
        }
        let mut req = [0u8; 256];
        let _ = sock.read(&mut req).await;
        let mut body = heapless::String::<768>::new();
        let _ = body
            .push_str("HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n");
        report(&mut body);
        let mut rest = body.as_bytes();
        while !rest.is_empty() {
            match sock.write(rest).await {
                Ok(0) | Err(_) => break,
                Ok(n) => rest = rest.get(n..).unwrap_or(&[]),
            }
        }
        let _ = sock.flush().await;
        sock.close();
        Timer::after(Duration::from_millis(20)).await;
        sock.abort();
    }
}

/// Measurement aid (`phy-hook`): ESP-IDF's `DPORT_REG_READ` sequence for the PHY/RTC blobs,
/// overriding esp-phy's `PROVIDE(esp_dport_access_reg_read = __esp_phy_...)`: mask interrupts to
/// level 5, a dummy read of a non-FIFO space-B register (UART0 DATE), then the read.
#[cfg(feature = "phy-hook")]
#[unsafe(no_mangle)]
#[esp_hal::ram]
unsafe extern "C" fn esp_dport_access_reg_read(reg: u32) -> u32 {
    let value: u32;
    // SAFETY: the blobs pass a register address; PS is restored before returning.
    unsafe {
        core::arch::asm!(
            "rsil {ps}, 5",
            "l32i {apb}, {apb_addr}, 0",
            "l32i {value}, {addr}, 0",
            "wsr.ps {ps}",
            "rsync",
            ps = out(reg) _,
            apb = out(reg) _,
            value = out(reg) value,
            apb_addr = in(reg) 0x3FF4_0078u32,
            addr = in(reg) reg,
            options(nostack),
        );
    }
    value
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    // SAFETY: the console UART and its pin are taken over for this last message before the reset.
    #[cfg(not(feature = "emu-console"))]
    let (uart, pin) = unsafe {
        (
            esp_hal::peripherals::UART2::steal(),
            esp_hal::peripherals::GPIO16::steal(),
        )
    };
    // SAFETY: as above (emulator only).
    #[cfg(feature = "emu-console")]
    let (uart, pin) = unsafe {
        (
            esp_hal::peripherals::UART0::steal(),
            esp_hal::peripherals::GPIO1::steal(),
        )
    };
    if let Ok(tx) = UartTx::new(uart, UartConfig::default()) {
        let mut tx = tx.with_tx(pin);
        let mut s = heapless::String::<256>::new();
        let _ = write!(s, "\r\nPANIC: {}\r\n", info);
        write_all(&mut tx, s.as_bytes());
    }
    esp_hal::system::software_reset()
}

#[cfg(not(feature = "single"))]
static CORE1_STACK: static_cell::ConstStaticCell<esp_hal::system::Stack<8192>> =
    static_cell::ConstStaticCell::new(esp_hal::system::Stack::new());
#[cfg(not(feature = "single"))]
static CORE1_EXECUTOR: StaticCell<esp_rtos::embassy::Executor> = StaticCell::new();
static NET_RES: StaticCell<StackResources<4>> = StaticCell::new();

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    // GPIO1 is the controller's RX on the WiFi v1 board, and keeps its IO_MUX default U0TXD (where
    // the ROM `ets_printf` of the radio blobs writes) unless routed away: hold it high, the UART
    // idle level, as a plain GPIO output for the whole run. Before this line only the ROM and the
    // bootloader have printed, as any firmware's do.
    #[cfg(not(feature = "emu-console"))]
    let _gpio1_idle = esp_hal::gpio::Output::new(
        peripherals.GPIO1,
        esp_hal::gpio::Level::High,
        esp_hal::gpio::OutputConfig::default(),
    );
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: 98_768);
    esp_alloc::heap_allocator!(size: 52 * 1024);

    #[cfg(not(feature = "emu-console"))]
    let (console_uart, console_pin) = (peripherals.UART2, peripherals.GPIO16);
    #[cfg(feature = "emu-console")]
    let (console_uart, console_pin) = (peripherals.UART0, peripherals.GPIO1);
    let mut console = UartTx::new(console_uart, UartConfig::default())
        .expect("console uart")
        .with_tx(console_pin);
    let mut s = heapless::String::<256>::new();
    let rev = esp_hal::efuse::chip_revision();
    let _ = write!(
        s,
        "\r\ndport-stress {} rev v{}.{} reset {:?} wifi={}\r\n",
        MODE,
        rev.major,
        rev.minor,
        esp_hal::system::reset_reason(),
        if SSID.is_some() { "configured" } else { "none" },
    );
    write_all(&mut console, s.as_bytes());

    // Reference values, read while only this CPU runs (no errata possible yet).
    for (r, addr) in REFS.iter().zip(CONSTS) {
        let v = rd(addr);
        r.store(v, Ordering::Relaxed);
    }
    // TIMG1 timer 0 at 1 MHz (APB 80 MHz / 80), counting up from 0. Keep the group (its clock).
    let _timg1 = TimerGroup::new(peripherals.TIMG1);
    wr(T1_CONFIG, (1 << 31) | (1 << 30) | (80 << 13));
    wr(T1_LOAD_LO, 0);
    wr(T1_LOAD_HI, 0);
    wr(T1_LOAD, 1);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    let uart1 = peripherals.UART1;
    let rx_pin = peripherals.GPIO3;
    let make_rx = move || {
        UartRx::new(uart1, UartConfig::default())
            .expect("uart1")
            .with_rx(rx_pin)
            .into_async()
    };

    #[cfg(not(feature = "single"))]
    {
        // Bench 2026-12-09: after an OTA the APP CPU may be left running; park it before starting it.
        let mut cpu_ctrl = peripherals.CPU_CTRL;
        // SAFETY: nothing of ours runs on the APP CPU yet; `start_second_core` restarts it.
        unsafe {
            esp_hal::system::CpuControl::new(cpu_ctrl.reborrow())
                .park_core(esp_hal::system::Cpu::AppCpu);
        }
        esp_rtos::start_second_core(
            cpu_ctrl,
            peripherals.FROM_CPU_INTR1,
            CORE1_STACK.take(),
            move || {
                let rx = make_rx();
                CORE1_EXECUTOR
                    .init(esp_rtos::embassy::Executor::new())
                    .run(|spawner| {
                        spawner.spawn(probe_task().expect("probe task"));
                        spawner.spawn(uart1_rx_task(rx).expect("uart1 task"));
                    })
            },
        );
    }
    #[cfg(feature = "single")]
    spawner.spawn(uart1_rx_task(make_rx()).expect("uart1 task"));

    spawner.spawn(probe_task().expect("probe task"));
    spawner.spawn(ticker_task().expect("ticker task"));
    spawner.spawn(console_task(console).expect("console task"));

    // esp-emu 1.5.0 never returns from the classic chip's Wi-Fi setup (tests/l2/README.md).
    #[cfg(not(feature = "emu-console"))]
    {
        let rng = esp_hal::rng::Rng::new();
        let seed = (u64::from(rng.random()) << 32) | u64::from(rng.random());
        // An error is reported as `wifi=down`; the probes run on regardless.
        if let Ok(controller) = WifiController::new(peripherals.WIFI, ControllerConfig::default()) {
            let (stack, runner) = embassy_net::new(
                Interface::station(),
                embassy_net::Config::dhcpv4(Default::default()),
                NET_RES.init(StackResources::new()),
                seed,
            );
            spawner.spawn(net_task(runner).expect("net task"));
            spawner.spawn(http_task(stack).expect("http task"));
            spawner.spawn(wifi_task(controller).expect("wifi task"));
        }
    }
    loop {
        Timer::after(Duration::from_secs(3600)).await;
    }
}
