//! One HTTPS client connection (mbedtls-rs 0.4, prebuilt MbedTLS 3.x) with free-heap logging
//! before / during / after, to size TLS for OCPP/MQTTS later. Runs once after the STA is up and
//! then every 10 minutes.
//!
//! Certificate verification is off (`AuthMode::None`): this spike measures heap and flash only.
//! Production code must pin a CA bundle.

use core::cell::RefCell;
use core::ffi::CStr;

use embassy_futures::select::{Either, select};
use embassy_net::{Stack, tcp::TcpSocket};
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use embassy_time::{Duration, Timer};
use esp_hal::rng::{Trng, TrngSource};
use log::{info, warn};
use mbedtls_rs::{AuthMode, ClientSessionConfig, Session, SessionConfig, Tls, io::Write};
use static_cell::StaticCell;

use crate::heap;

/// Host and path come from the build environment; the default is a public HTTPS site.
const HOST: &CStr = match option_env!("NOVA_TLS_HOST") {
    Some(_) => c"set-by-build",
    None => c"example.com",
};
const HOST_STR: &str = match option_env!("NOVA_TLS_HOST") {
    Some(h) => h,
    None => "example.com",
};

/// TCP port of the HTTPS server (build-time `NOVA_TLS_PORT`, default 443).
const PORT: u16 = match option_env!("NOVA_TLS_PORT") {
    Some(p) => parse_port(p),
    None => 443,
};

const fn parse_port(s: &str) -> u16 {
    let b = s.as_bytes();
    let mut i = 0;
    let mut v = 0u32;
    while i < b.len() {
        v = v * 10 + (b[i] - b'0') as u32;
        i += 1;
    }
    v as u16
}

/// Figures of the first probe, for `/status` (`None` fields = `na`; only filled when the probe succeeded).
#[derive(Clone, Default)]
pub struct Stats {
    /// `None` while the probe has not finished; then `Ok(())` or a short reason.
    pub result: Option<Result<(), &'static str>>,
    pub before: Option<usize>,
    pub min: Option<usize>,
    pub after: Option<usize>,
}

static STATS: Mutex<CriticalSectionRawMutex, RefCell<Stats>> = Mutex::new(RefCell::new(Stats {
    result: None,
    before: None,
    min: None,
    after: None,
}));

pub fn stats() -> Stats {
    STATS.lock(|s| s.borrow().clone())
}

/// Free-heap low-water mark during the probe: sampled every 10 ms while the probe future
/// is pending (it yields on every network wait, but not inside one crypto computation).
async fn sample_min(low: &core::sync::atomic::AtomicUsize) -> ! {
    loop {
        low.fetch_min(heap::free(), core::sync::atomic::Ordering::Relaxed);
        Timer::after(Duration::from_millis(10)).await;
    }
}

static TRNG: StaticCell<Trng> = StaticCell::new();
static TRNG_SOURCE: StaticCell<TrngSource<'static>> = StaticCell::new();

pub fn trng(source: TrngSource<'static>) -> &'static mut Trng {
    // Keep the entropy source alive for the whole run.
    TRNG_SOURCE.init(source);
    TRNG.init(Trng::try_new().expect("TrngSource is alive"))
}

#[embassy_executor::task]
pub async fn tls_task(stack: Stack<'static>, trng: &'static mut Trng) -> ! {
    let tls = match Tls::new(trng) {
        Ok(t) => t,
        Err(e) => {
            warn!("tls: init failed: {:?}", e);
            loop {
                Timer::after(Duration::from_secs(3600)).await;
            }
        }
    };

    loop {
        stack.wait_config_up().await;
        Timer::after(Duration::from_secs(15)).await; // let DHCP/MQTT/mDNS settle first
        let first = !matches!(stats().result, Some(Ok(())));
        let before = heap::free();
        let low = core::sync::atomic::AtomicUsize::new(before);
        let outcome = match select(https_get(stack, &tls), sample_min(&low)).await {
            Either::First(r) => r,
            Either::Second(never) => never,
        };
        let after = heap::log("tls:after");
        let min = low.load(core::sync::atomic::Ordering::Relaxed).min(after);
        match outcome {
            Ok(bytes) => {
                info!(
                    "tls: GET ok, {} bytes read; heap before={} min={} after={}",
                    bytes, before, min, after
                );
                if first {
                    STATS.lock(|s| {
                        *s.borrow_mut() = Stats {
                            result: Some(Ok(())),
                            before: Some(before),
                            min: Some(min),
                            after: Some(after),
                        }
                    });
                }
            }
            Err(e) => {
                warn!("tls: GET failed: {}", e);
                if first {
                    STATS.lock(|s| s.borrow_mut().result = Some(Err(e)));
                }
            }
        }
        Timer::after(Duration::from_secs(600)).await;
    }
}

async fn https_get(stack: Stack<'static>, tls: &Tls<'_>) -> Result<usize, &'static str> {
    heap::log("tls:before");
    let ip = crate::mqtt::resolve(stack, HOST_STR)
        .await
        .ok_or("resolve")?;

    let mut rx = [0u8; 2048];
    let mut tx = [0u8; 1024];
    let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
    socket.set_timeout(Some(Duration::from_secs(20)));
    socket
        .connect((ip, PORT))
        .await
        .map_err(|_| "tcp connect")?;

    let mut config = ClientSessionConfig::new();
    config.server_name = Some(HOST);
    config.auth_mode = AuthMode::None;
    let mut session = Session::new(tls.reference(), socket, &SessionConfig::Client(config))
        .map_err(|_| "session new")?;
    heap::log("tls:session-created");

    session
        .write_all(b"GET / HTTP/1.0\r\nHost: ")
        .await
        .map_err(|e| {
            warn!("tls: handshake/write error: {:?}", e);
            "write"
        })?;
    session
        .write_all(HOST_STR.as_bytes())
        .await
        .map_err(|_| "write")?;
    session
        .write_all(b"\r\nConnection: close\r\n\r\n")
        .await
        .map_err(|_| "write")?;
    heap::log("tls:handshake-done");

    let mut total = 0;
    let mut buf = [0u8; 512];
    loop {
        let n = session.read(&mut buf).await.map_err(|_| "read")?;
        if n == 0 {
            break;
        }
        total += n;
        if total == n {
            heap::log("tls:first-data");
        }
    }
    let _ = session.close().await;
    Ok(total)
}
