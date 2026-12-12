//! Stack high-water marks, by painting: the main (executor) thread, where every core 0 Embassy
//! task runs, and the control turn's stack (core 1, or the single-core control thread).

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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

/// Top of the main stack, i.e. the end of the linker's `dram_seg`: every static of this image in
/// that segment lies below it.
#[cfg(feature = "esp32")]
pub fn main_top() -> usize {
    bounds().1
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
    if let Some((used, total)) = control_high_water() {
        let which = if CONTROL_IN_THREAD.load(Ordering::Relaxed) {
            "control thread"
        } else {
            "core1"
        };
        // `turns` is the core-1 progress counter (`CORE1_ALIVE`, the one the watchdog supervises): a
        // line that repeats it unchanged is a stuck control turn (task 3.3).
        let turns = crate::shared::CORE1_ALIVE.load(Ordering::Relaxed);
        info!(
            "STACK {} high-water: {} of {} bytes, turns {}",
            which, used, total, turns
        );
    }
}

/// The painted window of the control turn's stack (core 1, or the single-core control thread):
/// `[CONTROL_LOW, CONTROL_TOP)`, 0 before it is painted.
static CONTROL_LOW: AtomicUsize = AtomicUsize::new(0);
static CONTROL_TOP: AtomicUsize = AtomicUsize::new(0);
static CONTROL_IN_THREAD: AtomicBool = AtomicBool::new(false);
// The bottom of the stack holds the stack guard word and the entry closure that esp-hal copies
// there before the core starts (a few dozen bytes); never count that area as used.
const CORE1_GUARD_SKIP: usize = 256;
// The bottom of an esp-rtos thread stack holds its guard word (`ESP_HAL_CONFIG_STACK_GUARD_OFFSET`
// bytes up, 60 by default). `paint_thread` only knows its own frame, which sits below the thread's
// entry frames, so it places the bottom as if those frames were empty and stays this far above it.
const THREAD_GUARD_SKIP: usize = 512;

fn remember_control(low: usize, top: usize, in_thread: bool) {
    CONTROL_IN_THREAD.store(in_thread, Ordering::Relaxed);
    CONTROL_TOP.store(top, Ordering::Relaxed);
    CONTROL_LOW.store(low, Ordering::Release);
}

/// Paint a core 1 stack before the core is started, and remember it for `control_high_water`.
pub fn paint_core1(base: *mut u8, size: usize) {
    let mut p = base as usize;
    let end = p + size;
    while p < end {
        // SAFETY: the caller owns the whole stack and nothing runs on it yet.
        unsafe { write_volatile(p as *mut u32, PATTERN) };
        p += 4;
    }
    remember_control(base as usize + CORE1_GUARD_SKIP, end, false);
}

/// Paint the unused part of the stack of the thread this runs on, which must have just started
/// on a `size`-byte stack, and remember it for `control_high_water`. Peaks are counted from this
/// frame, so the few entry frames above it are left out.
///
/// Never inlined, for the reason given at `paint`.
#[inline(never)]
pub fn paint_thread(size: usize) {
    let marker = 0u8;
    let sp = (&raw const marker) as usize & !3;
    let low = sp + THREAD_GUARD_SKIP - size;
    let mut p = low;
    while p < sp - MARGIN {
        // SAFETY: [low, sp - MARGIN) is unused stack of this thread, below the current frame and
        // above the guard area at its bottom.
        unsafe { write_volatile(p as *mut u32, PATTERN) };
        p += 4;
    }
    remember_control(low, sp, true);
}

/// (peak bytes used, measured bytes) of the control turn's stack, `None` before it is painted.
pub fn control_high_water() -> Option<(usize, usize)> {
    let low = CONTROL_LOW.load(Ordering::Acquire);
    let top = CONTROL_TOP.load(Ordering::Relaxed);
    if low == 0 {
        return None;
    }
    let mut p = low;
    // SAFETY: reads inside the painted window of the control stack.
    while p < top && unsafe { read_volatile(p as *const u32) } == PATTERN {
        p += 4;
    }
    Some((top - p, top - low))
}
