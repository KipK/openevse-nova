//! Heap setup and free-heap logging (design D14: free heap after every M1 service >= 80 KB).

use core::sync::atomic::{AtomicUsize, Ordering};

use embassy_time::{Duration, Timer};
use log::info;

// Classic ESP32: DRAM left after .data/.bss/stacks. Sizes are chosen so the image links and
// leaves room for Wi-Fi (~50-60 KB) + one future TLS session (~40 KB) + TCP/HTTP buffers.
#[cfg(feature = "esp32")]
const RECLAIMED_BYTES: usize = 98_768; // region freed by the ROM bootloader, esp-hal template value
#[cfg(feature = "esp32s3")]
const RECLAIMED_BYTES: usize = 73_744;

// 44 KB on the classic chip since task 5.1: the HTTP connection tasks' socket buffers and the two
// network stacks took the static data past what leaves the 32 KB main stack (design D14), and the
// main heap is what gives first. Free heap on the classic chip is L3 (esp-emu cannot run its radio).
#[cfg(feature = "esp32")]
const MAIN_BYTES: usize = 44 * 1024;
#[cfg(feature = "esp32s3")]
const MAIN_BYTES: usize = 64 * 1024;

static MIN_FREE: AtomicUsize = AtomicUsize::new(usize::MAX);

pub fn init() {
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: RECLAIMED_BYTES);
    esp_alloc::heap_allocator!(size: MAIN_BYTES);
}

/// Single layout (design D16, task 1.10): the static core 1 stack is never used, so it becomes
/// heap. It is the third and last region esp-alloc 0.11 accepts.
pub fn donate<const N: usize>(stack: &'static mut esp_hal::system::Stack<N>) {
    // SAFETY: `stack` is borrowed exclusively for the life of the firmware, so nothing else uses
    // that memory.
    unsafe {
        esp_alloc::HEAP.add_region(esp_alloc::HeapRegion::new(
            stack.mem.as_mut_ptr().cast::<u8>(),
            N,
            esp_alloc::MemoryCapability::Internal.into(),
        ));
    }
}

pub fn free() -> usize {
    let free = esp_alloc::HEAP.free();
    MIN_FREE.fetch_min(free, Ordering::Relaxed);
    free
}

/// Lowest free heap seen by `free()` (the heap task samples it every second).
#[cfg(feature = "test-hooks")]
pub fn min_free() -> usize {
    MIN_FREE.load(Ordering::Relaxed)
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
            info!("NET ap_clients={}", crate::wifi::ap_clients());
        }
    }
}
