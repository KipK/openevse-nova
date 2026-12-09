//! Heap setup and free-heap logging. Numbers feed the D6 table (free heap at start, during TLS).

use core::sync::atomic::{AtomicUsize, Ordering};

use embassy_time::{Duration, Timer};
use log::info;

// Classic ESP32: DRAM left after .data/.bss/stacks. Sizes are chosen so the image links and
// leaves room for Wi-Fi (~50-60 KB) + one TLS session (~40 KB) + TCP/MQTT/HTTP buffers.
#[cfg(feature = "esp32")]
const RECLAIMED_BYTES: usize = 98_768; // region freed by the ROM bootloader, esp-hal template value
#[cfg(feature = "esp32s3")]
const RECLAIMED_BYTES: usize = 73_744;

#[cfg(feature = "esp32")]
const MAIN_BYTES: usize = 36 * 1024; // bench 2026-12-09: 52 KB left a 19 KB core-0 stack, overflowed in OtaUpdater::new on hardware
#[cfg(feature = "esp32s3")]
const MAIN_BYTES: usize = 64 * 1024;

static MIN_FREE: AtomicUsize = AtomicUsize::new(usize::MAX);

pub fn init() {
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: RECLAIMED_BYTES);
    esp_alloc::heap_allocator!(size: MAIN_BYTES);
}

/// Lowest free heap seen by any sample since boot (sampled every second and on every `free()`).
pub fn min_free() -> usize {
    free(); // fold in the current value
    MIN_FREE.load(Ordering::Relaxed)
}

pub fn free() -> usize {
    let free = esp_alloc::HEAP.free();
    MIN_FREE.fetch_min(free, Ordering::Relaxed);
    free
}

/// Log free/used/min-free heap with a tag (`start`, `tls:before`, ...). Returns the free bytes.
pub fn log(tag: &str) -> usize {
    let free = free();
    info!(
        "HEAP {}: free={} used={} min_free={}",
        tag,
        free,
        esp_alloc::HEAP.used(),
        MIN_FREE.load(Ordering::Relaxed)
    );
    free
}

#[embassy_executor::task]
pub async fn heap_task() {
    let mut ticks = 0u32;
    loop {
        // Sample every second to keep a usable low-water mark; log every 10 s.
        Timer::after(Duration::from_secs(1)).await;
        free();
        ticks += 1;
        if ticks.is_multiple_of(10) {
            log("periodic");
            crate::stack::log();
        }
    }
}
