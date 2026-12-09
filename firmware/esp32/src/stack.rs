//! Stack high-water mark of the main (executor) thread, by painting. All Embassy tasks run on
//! this one stack, so its peak is the number that matters for the comparison.

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicUsize, Ordering};

use log::info;

unsafe extern "C" {
    static _stack_start_cpu0: u32;
    static __stack_chk_guard: u32;
}

const PATTERN: u32 = 0xA5A5_A5A5;
// Keep clear of the live frames of `paint` and its callers.
const MARGIN: usize = 1024;

fn bounds() -> (usize, usize) {
    // Linker-provided symbols, only their addresses are used.
    let top = (&raw const _stack_start_cpu0) as usize;
    // The guard word sits at the stack limit used by overflow detection.
    let limit = (&raw const __stack_chk_guard) as usize + 4;
    (limit, top)
}

/// Paint the unused part of the stack. Call once, early in `main`.
///
/// Never inlined: `marker` must sit in this function's own frame, below every byte of the
/// caller's. Inlined into `main`'s poll function, whose frame grew past `MARGIN` when the boot
/// configuration and the `Charger` were built there (task 3.1; task 2.3's boot reads did the
/// same), `marker` landed in the middle of that frame and the paint overwrote its live part,
/// spilled registers included: the next lock compared against 0xA5A5A5A5 and core 0 spun for
/// ever before its first log line (L2, esp32s3).
#[inline(never)]
pub fn paint() {
    let (limit, top) = bounds();
    let marker = 0u8;
    let sp = (&raw const marker) as usize;
    if sp < limit + MARGIN || sp > top {
        // Not running on the boot stack: painting would corrupt live memory.
        info!(
            "STACK paint skipped: sp {:#x} outside [{:#x}, {:#x}]",
            sp, limit, top
        );
        return;
    }
    let end = (sp - MARGIN) & !3;
    let mut p = limit;
    while p < end {
        // SAFETY: [limit, sp - MARGIN) is unused stack below the current frame.
        unsafe { write_volatile(p as *mut u32, PATTERN) };
        p += 4;
    }
}

/// (peak bytes used, usable bytes) since `paint`.
pub fn high_water() -> (usize, usize) {
    let (limit, top) = bounds();
    let mut p = limit;
    // SAFETY: reads of the stack region above the guard word.
    while p < top && unsafe { read_volatile(p as *const u32) } == PATTERN {
        p += 4;
    }
    (top - p, top - limit)
}

pub fn log() {
    let (used, total) = high_water();
    info!("STACK main high-water: {} of {} bytes", used, total);
    if let Some((used, total)) = core1_high_water() {
        info!("STACK core1 high-water: {} of {} bytes", used, total);
    }
}

/// Core 1 (RAPI) stack: `[base, base + size)` as handed to `esp_rtos::start_second_core`.
static CORE1_BASE: AtomicUsize = AtomicUsize::new(0);
static CORE1_SIZE: AtomicUsize = AtomicUsize::new(0);
// The bottom of the stack holds the stack guard word and the entry closure that esp-hal copies
// there before the core starts (a few dozen bytes); never count that area as used.
const CORE1_GUARD_SKIP: usize = 256;

/// Paint a core 1 stack before the core is started, and remember it for `core1_high_water`.
pub fn paint_core1(base: *mut u8, size: usize) {
    let mut p = base as usize;
    let end = p + size;
    while p < end {
        // SAFETY: the caller owns the whole stack and nothing runs on it yet.
        unsafe { write_volatile(p as *mut u32, PATTERN) };
        p += 4;
    }
    CORE1_SIZE.store(size, Ordering::Relaxed);
    CORE1_BASE.store(base as usize, Ordering::Release);
}

/// (peak bytes used, usable bytes) of the core 1 stack, `None` before `paint_core1`.
pub fn core1_high_water() -> Option<(usize, usize)> {
    let base = CORE1_BASE.load(Ordering::Acquire);
    let size = CORE1_SIZE.load(Ordering::Relaxed);
    if base == 0 {
        return None;
    }
    let mut p = base + CORE1_GUARD_SKIP;
    // SAFETY: reads inside the static core 1 stack.
    while p < base + size && unsafe { read_volatile(p as *const u32) } == PATTERN {
        p += 4;
    }
    Some((base + size - p, size - CORE1_GUARD_SKIP))
}
