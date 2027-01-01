//! Heap setup and free-heap logging (design D14: free heap after every M1 service >= 80 KB).

use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicUsize, Ordering};

use embassy_time::{Duration, Timer};
use log::info;
#[cfg(feature = "esp32")]
use log::warn;

// Classic ESP32: DRAM left after .data/.bss/stacks. Sizes are chosen so the image links and
// leaves room for Wi-Fi (~50-60 KB) + one TLS session (~12 KB) + TCP/HTTP buffers.
// On esp32 this is the whole of esp-hal's `dram2_seg` (0x3ffe7e30, 98,768 B): the region freed by
// the second-stage bootloader. Filling it means the linker can only place `RECLAIMED` at the
// segment's origin, which `reclaim_rom_ram` relies on.
#[cfg(feature = "esp32")]
const RECLAIMED_BYTES: usize = 98_768;
// esp32s3: the whole of `dram2_seg` too. esp-hal 1.3.0 ends that segment 8 KB lower than 1.2.3
// (0x3fceb710 instead of 0x3fced710), so it holds 65,552 B instead of 73,744 B; the main heap below
// takes the 8 KB back, so the L2 heap is the one measured before (task 1.9).
#[cfg(feature = "esp32s3")]
const RECLAIMED_BYTES: usize = 65_552;

// The core-1 stack is taken from the heap since task 5.12 (8 KB, `main.rs`), so the main heap gets
// back the 8 KB that the static stack held in `.bss`, on both chips. Classic chip: 44 KB at task
// 5.1 (the HTTP tasks' socket buffers and the two network stacks took the static data past what
// leaves the 32 KB main stack, design D14), 52 KB again since 5.12. Free heap on the classic chip
// is L3 (esp-emu cannot run its radio). Less 256 B since task 9.4: the record map's read cache
// (design D7) grew the `config` task's static future by 96 B and `main`'s by 48 B, past the 48 B
// the `test` image had over the 32 KB main stack floor (design D14: this is the balancing item).
// Test images give 256 B more for the store timing statics of `hooks` (task 9.4 on silicon), and
// 512 B more for the crate's key cache and the collection guard of design D17 (the `config`
// task's future, which took the `test` image's margin below the floor; release kept its heap).
// 4 KB less since `m1-web-ui` task 3.8: the third access point HTTP task (its socket buffers and
// future, about 3.8–4.0 KB of core-0 statics). 4 KB less again since `m1-debug-console` task 4.1:
// the console ring (`logger.rs`, 4 KiB of `.bss` in every image kind) left the release image 3.5 KB
// under the 32 KB floor (its margin was 576 B). The classic ESP32 free heap bar (design D14, 80 KB)
// is re-checked at L3 (`m1-debug-console` task 4.3). Test images 1 KB less since `m1-debug-console`
// task 4.2: the console mailbox and busy slot (about 190 B of statics) and 210 B more of `.data`
// took 400 B of every image; the release image keeps 160 B over the floor, the test image was
// 192 B under it.
// 2,048 B less in the release image since `m2-mqtt-client` (tasks 5.1 to 5.5): the MQTT route and
// the `Call` growth of the installer MQTT PUT (group 4) had already left the image 352 B under the
// floor, the MQTT task adds 1,210 B of named statics (its task pool 640 B, a socket slot 352 B, the
// readings 128 B, the rest small), and the margin was 160 B again (176 B after the size audit, task 5.9): 352 + 1,210 + 160 = 1,722 B. The
// other ~326 B are section growth that is not in the named symbols (`.data` grew 512 B in all, the
// named `.data` statics are 128 B: library statics of `minimq` and the socket state); they were not
// attributed symbol by symbol.
// The test image on the classic chip gives 1,280 B for the same reasons (48 B over the floor).
// The test image on the classic chip gives 256 B more since the merge of `m2-mqtt-client` into
// `m2-ota-not-while-charging` (62515210): each branch linked alone (96 B and 2,400 B over the floor),
// together the update hold and hand-over note statics (the `control` charger +32 B, the snapshot
// +24 B, the restart and `config` task pools +24 B, the slots +8 B, and ~90 B of unnamed `.data`)
// left it 80 B under. It is now 176 B over. The release image was not changed: it sits at 0 B over
// the floor, so its next static growth must be balanced here too.
// 128 B less in the release image since `m2-grid-voltage` (tasks 1.3 to 1.6b): the `control` charger
// grew 112 B (the voltage selector, the link's `$SV` state: unresolved value, last attempt time, input,
// window, loop breaker) and the main stack fell 112 B under the floor (32,656 B; the linker refused
// the image). Measured on `release esp32`: stack 32,768 B at 68f061ee, 32,656 B with the change;
// 128 B taken from the heap left 32,784 B, and task 2.1's state fields (8 B in `SNAPSHOT` and
// `.data`) brought it to 32,768 B, exactly the floor, at the end of the change. Task 3.1's reading is a plain function, so its 88 B
// snapshot stays on the stack and the `control_task` pool did not grow.
// 1,280 B back to both classic images since `m2-load-shedding` (task 4.4): the two event streams of
// the larger `STATE_BUF` (2,048 -> 2,688 B, task 4.3) take them from the heap, and the boot path
// refactor (task 0.3a) left the main stack that much more than it needs.
// 912 B less in the release image and 928 B less in the test images since `m2-solar-divert` (task
// 5.4): the stored solar settings and the two topics in the `config` manager (352 B), the solar
// state and two more measured inputs in the `control` charger (336 B), and the solar view, the
// readings, the settings cell, the PUT verdict and section growth (the rest). Both classic images
// are back at 1,040 B over the floor. The esp32s3 keeps its heap (that change's design, D11).
// 288 B less in the release image and 272 B less in the test images since `m2-session-limits` (task
// 3.3): the HTTP connection task pools (+160 B), the `config` manager (+64 B), the `control` charger
// (+40 B), the published session limit (+20 B) and alignment. The classic images are back at 1,040 B
// (release) and 1,024 B (test) over the floor. The esp32s3 keeps its heap.
// 944 B less in both classic images since `m2-schedule-boost` (task 4.3): the schedule in the
// `config` manager's copies, the slots and Boost in the `control` charger, the level cell and the
// published view. The classic images are back at 1,040 B (release) and 1,024 B (test) over the
// floor. The esp32s3 gets 4,096 B more from its main stack: the larger `STATE_BUF` left an upload
// beside two streams about 650 B short.
// 128 B less in the test image alone since `m5-overrun-signal`: its stack had fallen to 32,704 B, 64 B
// under the floor, and is now 64 B over. The release image keeps its heap: it links 32 B over the
// floor (32,800 B), so its next static growth must be balanced here.
// 14,560 B more in every image since `m6-ap-memory` (task 1.4): the access point's HTTP tasks and
// DHCP buffers left the static RAM for heap blocks held only while it runs, as much as the main
// stack gained on `release esp32`, so every margin over the floor is as before.
// 912 B less in the classic test images alone since `m6-tls-client` (task 2.1): the TLS client and
// `POST /debug/tls` add 744 B of `.data` (merged constants of the crypto libraries and switch tables,
// which esp-hal links into DRAM) and 168 B to the HTTP tasks. `test esp32` keeps its 48 B over the
// floor.
// 816 B less in the classic release image and 112 B less in the test one since `m6-github-update` (tasks
// 3.2 and 3.3), the first release with the TLS client: its 752 B of `.data`, and what the download adds.
// Both keep their 48 B over the floor.
// 112 B less in the classic release image and 128 B less in the test one since `m6-mqtt-tls` (tasks 1.1 to
// 2.3: the certificate job in the `config` manager, the switch tables of the three new error kinds).
// Both keep their 48 B over the floor.
// 64 B less in the classic release image and 96 B less in the test one since that change's tasks 1.4 and
// 3.1: the certificate's step in the `config` task (32 B), its sector in `main` (8 B) and section growth.
// Both keep their 48 B over the floor.
// 48 B less in the classic release image and 80 B less in the test one since `embedded-tls` comes from its
// next version (`m6-tls-client` 1.8): the random bytes of `tls-drivers` and the constants of the newer
// crypto crates. Both keep their 48 B over the floor.
#[cfg(all(feature = "esp32", not(feature = "test-hooks")))]
const MAIN_BYTES: usize =
    44 * 1024 - 2304 - 128 + 1280 - 912 - 288 - 944 + 14_560 - 816 - 112 - 64 - 48;
#[cfg(all(feature = "esp32", feature = "test-hooks"))]
const MAIN_BYTES: usize =
    44 * 1024 - 2048 - 1536 + 1280 - 928 - 272 - 944 - 128 + 14_560 - 912 - 112 - 128 - 96 - 80;
// esp32s3: the same 1,280 B for the same reason, from a main stack of about 94 KB (bound 24,576 B).
#[cfg(feature = "esp32s3")]
const MAIN_BYTES: usize = 80 * 1024 + 1280 + 4096 + 14_560;

#[esp_hal::ram(reclaimed)]
static mut RECLAIMED: MaybeUninit<[u8; RECLAIMED_BYTES]> = MaybeUninit::uninit();

static MIN_FREE: AtomicUsize = AtomicUsize::new(usize::MAX);

pub fn init() {
    // SAFETY: nothing else uses `RECLAIMED`'s memory (`reclaim_rom_ram` only reads its address),
    // and this runs once, from `main`, so the region is the heap's for the life of the firmware.
    unsafe {
        esp_alloc::HEAP.add_region(esp_alloc::HeapRegion::new(
            (&raw mut RECLAIMED).cast::<u8>(),
            RECLAIMED_BYTES,
            esp_alloc::MemoryCapability::Internal.into(),
        ));
    }
    esp_alloc::heap_allocator!(size: MAIN_BYTES);
}

// Classic ESP32 ROM RAM (task 5.12, design D14), from esp-hal 1.2.3 `ld/esp32/memory.x` and the ROM
// symbols of esp-rom-sys 0.1.5 `ld/esp32/rom/esp32.rom.ld` (unchanged in esp-hal 1.3.0, whose
// esp32 `dram2_seg` still starts at 0x3ffe7e30, and esp-rom-sys 0.1.6):
// - [0x3ffe0000, 0x3ffe0440) PRO CPU ROM .data/.bss (`UartDev`, `g_ticks_per_us_pro`,
//   `ets_intr_count`, `user_code_start`, ...): live, never given to the heap.
// - [0x3ffe0440, 0x3ffe1320) the ROM's xtos exception and interrupt tables (`_xtos_*`, up to
//   0x3ffe0858): dead, the vector table is esp-hal's (VECBASE) and nothing of ours or of the radio
//   blobs calls `ets_isr_attach` or `_xtos_set_*`.
// - [0x3ffe1320, 0x3ffe3f20) PRO CPU ROM stack (`_stack_sentry`, `__stack`): dead once the
//   reset handler has moved to `_stack_start_cpu0`.
// - [0x3ffe3f20, 0x3ffe4350) APP CPU ROM .data/.bss (`g_ticks_per_us_app`), [0x3ffe5230,
//   0x3ffe7e30) APP CPU ROM stack (`__stack_app`): used by the ROM while it starts core 1, never
//   once core 1 runs our code; never at all when the APP CPU is never started (single layout).
// ESP-IDF (cited by memory.x) reserves only the two ROM .data/.bss ranges and gives the rest to its
// heap once both cores run (the PRO one alone in its single-core build).
#[cfg(feature = "esp32")]
const ROM_RAM_START: usize = 0x3ffe_0440;
#[cfg(feature = "esp32")]
const ROM_RAM_END_DUAL: usize = 0x3ffe_3f20;
#[cfg(feature = "esp32")]
const ROM_RAM_END_SINGLE: usize = 0x3ffe_7e30;

/// Classic ESP32: give the ROM's dead RAM to the heap (task 5.12), the third and last region esp-alloc
/// accepts (0.11, and 0.12's default `ESP_ALLOC_CONFIG_MAX_REGIONS`). Call once, after the control
/// turn has started: `control_running` says it runs our code (the RAPI UART was created), so in the
/// dual layout the APP CPU is out of the ROM.
///
/// Never overlaps: if the reclaimed region (the dram2 segment) starts below the end of this range,
/// or the main stack reaches above its start (a future esp-hal linker script), or core 1 may still
/// be in the ROM (dual), or the APP CPU is not stopped (single), the region is skipped with a
/// warning, never added.
#[cfg(feature = "esp32")]
pub fn reclaim_rom_ram(layout: crate::cores::Layout, control_running: bool) {
    let end = match layout {
        crate::cores::Layout::Dual => ROM_RAM_END_DUAL,
        // The single range includes the APP CPU's ROM stack and data: only while that CPU is
        // really stopped (`main` parks it; a debugger reset or a later start would not be seen
        // otherwise). A running APP CPU here is not ours and may be anywhere, ROM included.
        crate::cores::Layout::Single => {
            if crate::cores::app_cpu_running() {
                warn!("HEAP rom region skipped: single layout, but the APP CPU is running");
                return;
            }
            ROM_RAM_END_SINGLE
        }
    };
    let reclaimed = (&raw const RECLAIMED) as usize;
    let main_top = crate::stack::main_top();
    if reclaimed < end || main_top > ROM_RAM_START {
        warn!(
            "HEAP rom region [{:#x}, {:#x}) skipped: reclaimed region at {:#x}, main stack top {:#x}",
            ROM_RAM_START, end, reclaimed, main_top
        );
        return;
    }
    if layout == crate::cores::Layout::Dual && !control_running {
        warn!("HEAP rom region skipped: core 1 may still be in the ROM");
        return;
    }
    // SAFETY: [ROM_RAM_START, end) is RAM the ROM no longer uses (see the constants), outside every
    // linker section of this image (checked just above against the main stack top, the end of
    // `dram_seg`, and the dram2 segment's origin), and added once.
    unsafe {
        esp_alloc::HEAP.add_region(esp_alloc::HeapRegion::new(
            ROM_RAM_START as *mut u8,
            end - ROM_RAM_START,
            esp_alloc::MemoryCapability::Internal.into(),
        ));
    }
    info!(
        "HEAP rom region [{:#x}, {:#x}) added: {} B",
        ROM_RAM_START,
        end,
        end - ROM_RAM_START
    );
}

// Not inlined: seven callers, each would carry the region walk and the minimum update (m1-ota task 4.1).
#[inline(never)]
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
        #[cfg(not(feature = "test-hooks"))]
        Timer::after(Duration::from_secs(1)).await;
        // Test images: the same second in 10 ms ticks, each late by the time the core-0 executor
        // ran something else without yielding (a store's synchronous flash reads, design D7).
        #[cfg(feature = "test-hooks")]
        for _ in 0..100 {
            let due = embassy_time::Instant::now() + Duration::from_millis(10);
            Timer::at(due).await;
            crate::hooks::note_core0_lag(
                embassy_time::Instant::now().saturating_duration_since(due),
            );
            crate::hooks::release_due_heap();
        }
        free();
        ticks += 1;
        if ticks.is_multiple_of(10) {
            log("periodic");
            crate::stack::log();
            #[cfg(feature = "test-hooks")]
            crate::hooks::log_threads();
            info!("NET ap_clients={}", crate::wifi::ap_clients());
        }
    }
}
