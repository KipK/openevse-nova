//! Core-1 hold for flash operations (design D7, as built after the bench hang of 2026-12-12).
//!
//! Every SPI1 flash operation needs core 1 off the flash and the APB bus. Stalling it through
//! RTC_CNTL (esp-hal `park_core`, esp-storage's auto-park) stops it at an arbitrary instruction:
//! on the v3.0 board that froze core 0 on an SPI1 register load inside `esp_rom_spiflash_read`
//! until the TG0 watchdog reset, about one store in three, with the RAPI UART FIFO reads already
//! under the critical section (commit 6897f19), so the stall landing inside some other bus access
//! of core 1 is enough. ESP-IDF never stalls a running CPU for flash: it interrupts it and lets it
//! spin in IRAM. This module does the same:
//!
//! - core 1 binds [`hold_handler`] to `FROM_CPU_INTR2` at the highest Rust priority (3) once it
//!   runs ([`arm`], dual layout only);
//! - core 0, inside its critical section, sets `REQUESTED` and raises the interrupt ([`attempt`]);
//! - the handler (in IRAM) answers `HELD` and spins on a DRAM word, touching neither flash nor
//!   APB, until core 0 sets `IDLE` after the flash call.
//!
//! Core 1 takes the interrupt only with interrupts enabled, so never inside an esp-sync lock (they
//! mask levels 1 to 3 on the classic chip since esp-sync 0.4.0, 1 to 5 on esp32s3; this level 3
//! handler is masked either way) and never inside an esp-hal UART FIFO read (masked for errata
//! CPU-3.21).
//! The handler runs at level 3, so core 1's level 1 to 3 interrupts wait until it returns; nothing
//! above level 3 is bound on core 1. Core 0 asks from inside the global critical section: if
//! core 1 is waiting for that lock it cannot answer; core 0 then withdraws the request after
//! [`ATTEMPT_SPIN`] and tries again later (no deadlock, no stall).

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use embassy_time::{Duration, Instant};
use esp_hal::handler;
use esp_hal::interrupt::Priority;
use esp_hal::interrupt::software::SoftwareInterrupt;
use esp_hal::peripherals::FROM_CPU_INTR2;
use esp_hal::ram;

const IDLE: u32 = 0;
const REQUESTED: u32 = 1;
const HELD: u32 = 2;

/// The request word: core 0 writes `REQUESTED` and `IDLE`, the core-1 handler `HELD`.
static STATE: AtomicU32 = AtomicU32::new(IDLE);
/// Core 1 bound the handler (set once, never cleared).
static ARMED: AtomicBool = AtomicBool::new(false);

/// Longest core-0 spin, inside its critical section, for core 1 to answer one request.
pub const ATTEMPT_SPIN: Duration = Duration::from_micros(200);

/// Core 1, once, before its executor runs (dual layout only: in the single layout the control
/// thread runs on core 0, which must never hold itself).
pub fn arm(intr: FROM_CPU_INTR2<'static>) {
    let mut swi = SoftwareInterrupt::new(intr);
    // Binds and enables the interrupt on the calling core (esp-hal `bind_handler`), core 1 here.
    swi.set_interrupt_handler(hold_handler);
    ARMED.store(true, Ordering::Release);
}

/// Whether core 1 can be held (its handler is bound).
pub fn armed() -> bool {
    ARMED.load(Ordering::Acquire)
}

/// Core 1. Everything between the answer and the release runs from IRAM and DRAM only: an atomic
/// load in a loop. The interrupt is cleared before answering (that path may still use flash).
#[handler(priority = Priority::Priority3)]
#[ram]
fn hold_handler() {
    // SAFETY: only the request bit of this interrupt is cleared; core 0 raises it again per request.
    SoftwareInterrupt::<2>::new(unsafe { FROM_CPU_INTR2::steal() }).reset();
    if STATE
        .compare_exchange(REQUESTED, HELD, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return; // a request core 0 already withdrew
    }
    while STATE.load(Ordering::Acquire) == HELD {
        core::hint::spin_loop(); // `inline(always)`: stays in this IRAM function
    }
}

/// Core 0, inside its critical section: hold core 1, run `op`, release. `None` when core 1 did not
/// answer within [`ATTEMPT_SPIN`] (the request is withdrawn, `op` did not run); `Some` also carries
/// how long core 1 took to answer.
pub fn attempt<T>(op: &mut impl FnMut() -> T) -> Option<(T, Duration)> {
    let asked = Instant::now();
    STATE.store(REQUESTED, Ordering::Release);
    // SAFETY: raising is a single register write; core 1 owns the handler and the clear.
    SoftwareInterrupt::<2>::new(unsafe { FROM_CPU_INTR2::steal() }).raise();
    while STATE.load(Ordering::Acquire) != HELD {
        if asked.elapsed() >= ATTEMPT_SPIN
            && STATE
                .compare_exchange(REQUESTED, IDLE, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            return None;
        }
    }
    let answered = asked.elapsed();
    let out = op();
    STATE.store(IDLE, Ordering::Release);
    Some((out, answered))
}
