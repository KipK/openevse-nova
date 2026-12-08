//! Stack high-water mark of the main (executor) thread, by painting. All Embassy tasks run on
//! this one stack, so its peak is the number that matters for the comparison.

use core::ptr::{read_volatile, write_volatile};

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
}
