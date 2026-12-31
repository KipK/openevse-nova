//! Random numbers for everything that must not be guessed (change `m1-firmware-integration`,
//! design D13, task 4.5): the embassy-net seed (source ports, DNS ids, TCP sequence numbers), the
//! SNTP nonce, and, with the HTTP server, the session tokens, the input token and the PIN salts.
//!
//! Two rules:
//! 1. esp32s3: the `TrngSource` (SAR ADC entropy) is created once at boot and kept in a static for
//!    the life of the firmware: dropping it would turn every later draw back into pseudo-random
//!    numbers without any error. Nothing here can drop it. Classic ESP32: no `TrngSource` (task 1.9
//!    safety review). From esp-hal 1.3.0 (#6962) it really runs there: it puts SAR ADC2 in digital
//!    test mode, clocked from I2S0, for the life of the firmware, while Wi-Fi needs ADC2 (esp-radio
//!    claims it for the PHY) and ESP-IDF turns that source off before RF init. The radio is the
//!    classic chip's only entropy source, as with esp-hal 1.2.3, and `Trng::try_new` succeeds only
//!    once esp-radio has counted it, so a draw cannot be weaker than rule 2 allows.
//! 2. No draw before the radio has started. On the ESP32 family the hardware generator is only
//!    random while an RF entropy source runs, and `TrngSource` adds the ADC on top. esp-radio
//!    registers itself as that entropy source inside `WifiController::new` (its driver init calls
//!    `TrngSource::increase_entropy_source_counter`), so `radio_started` is called right after
//!    that returns `Ok`, and `fill` refuses before. A refused draw returns an error and logs it;
//!    callers must not fall back to anything weaker.
//!
//! Each purpose logs its first draw, so the L2 log order shows that the radio started before the
//! first seed, nonce, token or salt (`tests/l2/test_sntp.py`, `test_scenario_random_draws_wait_for_the_radio`).
//! `Token` and `PinSalt` are drawn by the login and PIN routes (`auth.rs`, task 5.6), `InputToken` by
//! its route (`token_path.rs`), `BootId` once by
//! `http::init` (`console_path.rs`).

use core::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "esp32s3")]
use esp_hal::peripherals::{ADC1, RNG};
use esp_hal::rng::Trng;
#[cfg(feature = "esp32s3")]
use esp_hal::rng::TrngSource;
use log::{info, warn};
#[cfg(feature = "esp32s3")]
use static_cell::StaticCell;

#[cfg(feature = "esp32s3")]
static SOURCE: StaticCell<TrngSource<'static>> = StaticCell::new();
static RADIO_STARTED: AtomicBool = AtomicBool::new(false);

/// What a draw is for. One flag per purpose, for the "first draw" log line.
#[derive(Clone, Copy, Debug)]
pub enum Purpose {
    /// The embassy-net stack seed.
    NetSeed,
    /// The 64-bit nonce of one SNTP request.
    SntpNonce,
    /// The 16 bytes of an installer session token (task 5.6).
    Token,
    /// The 16-byte salt of a new PIN record (task 5.6).
    PinSalt,
    /// The 32-bit boot identifier of the console (`m1-debug-console` D3), drawn once when the
    /// HTTP server starts. Not a secret: it only tells boots apart.
    BootId,
    /// The 32 bytes of a token for the HTTP reports (`m3-http-inputs` D2).
    InputToken,
    /// The jitter of one MQTT reconnection delay (`m2-mqtt-client` D3). Not a secret.
    MqttJitter,
    /// A draw made on purpose before the radio started (test images), which must be refused.
    #[cfg(feature = "test-hooks")]
    BeforeRadio,
    /// `GET /debug/rng` (test images only).
    #[cfg(feature = "test-hooks")]
    DebugRng,
    /// The 64 bytes of one TLS connection (`tls.rs`, test images only so far).
    #[cfg(feature = "test-hooks")]
    Tls,
}

const PURPOSES: usize = if cfg!(feature = "test-hooks") { 10 } else { 9 };
static FIRST: [AtomicBool; PURPOSES] = [const { AtomicBool::new(true) }; PURPOSES];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// `radio_started` has not been called.
    RadioNotStarted,
    /// No entropy source is counted: never expected after `init` on esp32s3; on the classic chip,
    /// only if the radio driver were shut down (Nova never drops its controller).
    NoSource,
}

/// Enable the TRNG source for the life of the firmware. Call once, before the radio starts.
#[cfg(feature = "esp32s3")]
pub fn init(rng: RNG<'static>, adc: ADC1<'static>) {
    SOURCE.init(TrngSource::new(rng, adc));
    info!("rng: TRNG source enabled and kept, draws refused until the radio has started");
}

/// Classic ESP32: no ADC entropy source (rule 1); the radio is the source.
#[cfg(feature = "esp32")]
pub fn init() {
    info!("rng: radio is the only entropy source, draws refused until the radio has started");
}

/// The radio driver is up: draws are allowed from now on.
pub fn radio_started() {
    RADIO_STARTED.store(true, Ordering::Release);
    info!("rng: radio started, draws allowed");
}

/// Fill `buf` with true random bytes, or refuse.
pub fn fill(purpose: Purpose, buf: &mut [u8]) -> Result<(), Refused> {
    if !RADIO_STARTED.load(Ordering::Acquire) {
        warn!("rng: {:?} draw refused, the radio has not started", purpose);
        return Err(Refused::RadioNotStarted);
    }
    let trng = Trng::try_new().map_err(|_| {
        warn!("rng: {:?} draw refused, no TRNG source", purpose);
        Refused::NoSource
    })?;
    trng.read(buf);
    if FIRST[purpose as usize].swap(false, Ordering::Relaxed) {
        info!("rng: first {:?} draw, {} bytes", purpose, buf.len());
    }
    Ok(())
}

/// One draw before the radio has started, to show at L2 that it is refused (test images only).
#[cfg(feature = "test-hooks")]
pub fn probe_before_radio() {
    let mut byte = [0u8; 1];
    match fill(Purpose::BeforeRadio, &mut byte) {
        Err(Refused::RadioNotStarted) => info!("rng: probe: the draw before the radio was refused"),
        other => warn!("rng: probe: UNEXPECTED result {:?}", other),
    }
}
