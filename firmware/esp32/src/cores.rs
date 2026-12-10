//! Core layout, chosen once at boot from the chip revision (spike `dport-errata`, 2026-12-10).
//!
//! ESP32 errata CPU-3.10 (revisions v0.0, v1.0, v1.1; fixed in v3.0): while one CPU reads
//! 0x3FF0_0000..0x3FF1_EFFF (DPORT), a read of 0x3FF4_0000..0x3FF7_FFFF (TIMG, UART, RTC, Wi-Fi
//! MAC) by the other CPU may return wrong data. esp-hal 1.2.3 (and 1.3.0) reads DPORT unguarded on
//! every level-triggered interrupt dispatch and every esp-rtos context switch
//! (`SoftwareInterrupt::raise`), and declares revisions below v3.0 unsupported, so the guard
//! cannot be added from this crate. On those chips the APP CPU is never started: with one CPU
//! the errata cannot happen.
//!
//! - `Dual`: v3.0 and later, and the ESP32-S3: the control turn runs on core 1 (design D2).
//! - `Single`: v0.x and v1.x: the control turn runs on core 0 in its own esp-rtos thread at the
//!   highest priority with its own stack, so the network tasks do not delay it; the code it runs
//!   is the same (`run_control`).
//!
//! The cross-core statics (`shared`) work unchanged with one core: they are critical-section or
//! atomic based. `ParkedFlash` parks nothing (`is_running(AppCpu)` is false) and still waits for
//! a completed control turn before each write or erase.

use core::cell::RefCell;
use core::ffi::c_void;

use alloc::boxed::Box;
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex as CS};

/// How the control turn is placed, decided once at boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Control on core 1, network on core 0.
    Dual,
    /// Everything on core 0, control in its own top-priority thread (errata CPU-3.10).
    Single,
}

/// First ESP32 revision without errata CPU-3.10.
#[cfg(feature = "esp32")]
const DUAL_CORE_MIN_REVISION: u16 = 300;

/// The layout for this chip. `force-single-core` (test images only, through `test-hooks`) takes the
/// single-core path on any chip, for L2.
pub fn layout() -> Layout {
    if cfg!(feature = "force-single-core") {
        return Layout::Single;
    }
    #[cfg(feature = "esp32")]
    {
        let rev = esp_hal::efuse::chip_revision();
        if rev < esp_hal::efuse::ChipRevision::from_combined(DUAL_CORE_MIN_REVISION) {
            return Layout::Single;
        }
    }
    Layout::Dual
}

/// Stack of the single-core control thread. Larger than the 8 KB core 1 stack: on Xtensa the level
/// 1-3 interrupt handlers (Wi-Fi MAC and blob ISRs among them) run on the stack of the thread they
/// interrupt, and with one CPU that is often this top-priority thread (design D14, D16). The unused
/// static core 1 stack goes to the heap instead (`heap::donate`).
const CONTROL_THREAD_STACK_BYTES: usize = 12 * 1024;

/// What the control thread runs (the same body core 1 runs); taken once by `control_thread`.
type ControlBody = Box<dyn FnOnce() + Send>;
static CONTROL_BODY: Mutex<CS, RefCell<Option<ControlBody>>> = Mutex::new(RefCell::new(None));

/// Single-core layout: run `body` in a new thread on core 0. The body creates the RAPI UART, so its
/// interrupt is bound to core 0, as it is to core 1 in the dual layout.
pub fn start_control_thread(body: impl FnOnce() + Send + 'static) {
    CONTROL_BODY.lock(|b| *b.borrow_mut() = Some(Box::new(body)));
    // esp-rtos's highest priority (31; radio threads get the priority the blobs ask for, clamped
    // to it, so at worst one of them shares it, time-sliced), so a turn is not delayed by the
    // network. The emulator image polls its UART and its deadlines with `yield_now`
    // (`emu-poll-rx`), which never blocks: there the thread shares the main thread's priority (0,
    // time-sliced), otherwise it would starve core 0.
    let priority = if cfg!(feature = "emu-poll-rx") {
        0
    } else {
        esp_radio_rtos_driver::max_task_priority()
    };
    // SAFETY: `control_thread` takes no parameter (null) and never returns; esp-rtos is started
    // (`esp_rtos::start` in `main`) before this is called.
    unsafe {
        esp_radio_rtos_driver::task_create(
            "control",
            control_thread,
            core::ptr::null_mut(),
            priority,
            Some(0),
            CONTROL_THREAD_STACK_BYTES,
        );
    }
}

extern "C" fn control_thread(_: *mut c_void) {
    crate::stack::paint_thread(CONTROL_THREAD_STACK_BYTES);
    let body = CONTROL_BODY.lock(|b| b.borrow_mut().take());
    // `start_control_thread` stored it before creating this thread, which runs once.
    body.expect("control thread body")()
}
