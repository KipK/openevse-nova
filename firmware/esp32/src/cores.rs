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
//! atomic based. `ParkedFlash` holds nothing ([`app_cpu_running`] is false) and still waits for
//! a completed control turn before each write or erase.
//!
//! The APP CPU is stopped and checked here through the registers, not through esp-hal's
//! `CpuControl` (task 1.9): since esp-hal 1.3.0 (#6706) `park_core` parks over IPC and does
//! nothing to an APP CPU that `CpuControl` did not start (the one found running after an OTA from
//! another firmware), and `is_running(AppCpu)` is false for it, whatever it executes.

use core::cell::RefCell;
use core::ffi::c_void;

use alloc::boxed::Box;
use embassy_sync::blocking_mutex::Mutex;
#[cfg(feature = "esp32")]
use esp_hal::peripherals::DPORT;
use esp_hal::peripherals::LPWR;
#[cfg(feature = "esp32s3")]
use esp_hal::peripherals::SYSTEM;

use crate::raw_lock::CriticalSectionRawMutex as CS;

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
/// interrupt, and with one CPU that is often this top-priority thread (design D14, D16). The core 1
/// stack is never allocated in this layout (task 5.12).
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
    // network. The emulator image polls its UART and its deadlines (`emu-poll-rx`), which never
    // blocks: there the thread shares the main thread's priority (0) and hands it core 0 at every
    // poll step ([`emu_poll_yield`]), otherwise it would starve core 0.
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

/// One poll step of the emulator image (`emu-poll-rx`), which polls its UART and its deadlines
/// instead of blocking: yield the esp-rtos thread, then the Embassy task. Under esp-emu 1.5.0 the
/// classic chip never time-slices (presumably its esp-rtos timer alarm never fires, as an Embassy
/// timer never wakes there, design D15); in the single layout the control thread, at the main
/// thread's priority, would then keep core 0 for ever (seen at L2 on task 1.9 and before it). The
/// thread yield is a software interrupt, which esp-emu delivers: it hands core 0 to the main thread
/// once per poll. On a core with no other ready thread (core 1 in the dual layout) it returns at
/// once.
#[cfg(feature = "emu-poll-rx")]
pub async fn emu_poll_yield() {
    esp_radio_rtos_driver::yield_task();
    embassy_futures::yield_now().await;
}

extern "C" fn control_thread(_: *mut c_void) {
    crate::stack::paint_thread(CONTROL_THREAD_STACK_BYTES);
    let body = CONTROL_BODY.lock(|b| b.borrow_mut().take());
    // `start_control_thread` stored it before creating this thread, which runs once.
    body.expect("control thread body")()
}

/// The RTC_CNTL software stall code of the APP CPU (`sw_stall_appcpu_c1` << 2 | `c0`).
const RTC_STALL_CODE: u8 = 0x86;

/// Stall (`true`) or release the APP CPU through RTC_CNTL, the register writes of esp-hal 1.2.3's
/// `CpuControl::park_core` and `unpark_core` (and of esp-hal 1.3.0's internal stall), on both
/// chips. The CPU stops at whatever instruction it is on.
///
/// # Safety
///
/// Never call it from the APP CPU. A stalled APP CPU may hold a lock or sit in a bus access: the
/// caller owns the consequences (design D7: only at the top of `main`, before anything of ours
/// runs there, and in the `rtc` bench diagnostic of `flash`).
pub unsafe fn rtc_stall_app_cpu(stall: bool) {
    let (c1, c0) = if stall {
        (RTC_STALL_CODE >> 2, RTC_STALL_CODE & 0b11)
    } else {
        (0, 0)
    };
    let rtc = LPWR::regs();
    // SAFETY: field writes of the documented stall code (esp-hal `internal_park_core`).
    rtc.sw_cpu_stall()
        .modify(|_, w| unsafe { w.sw_stall_appcpu_c1().bits(c1) });
    rtc.options0()
        .modify(|_, w| unsafe { w.sw_stall_appcpu_c0().bits(c0) });
}

/// Whether the APP CPU executes anything, read from the hardware: clock on, no run-stall, no RTC
/// stall. The test of esp-hal 1.2.3's `is_running`, which the D7 and D16 analyses rely on; esp-hal
/// 1.3.0's `is_running` only says whether `CpuControl` started it in this boot.
pub fn app_cpu_running() -> bool {
    #[cfg(feature = "esp32")]
    {
        let dport = DPORT::regs();
        if dport
            .appcpu_ctrl_b()
            .read()
            .appcpu_clkgate_en()
            .bit_is_clear()
            || dport.appcpu_ctrl_c().read().appcpu_runstall().bit_is_set()
        {
            return false;
        }
    }
    #[cfg(feature = "esp32s3")]
    {
        let ctrl = SYSTEM::regs().core_1_control_0().read();
        if ctrl.control_core_1_clkgate_en().bit_is_clear()
            || ctrl.control_core_1_runstall().bit_is_set()
        {
            return false;
        }
    }
    let rtc = LPWR::regs();
    let c1 = rtc.sw_cpu_stall().read().sw_stall_appcpu_c1().bits();
    let c0 = rtc.options0().read().sw_stall_appcpu_c0().bits();
    ((c1 << 2) | c0) != RTC_STALL_CODE
}
