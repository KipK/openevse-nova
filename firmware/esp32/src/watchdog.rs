//! Hardware watchdog (change `m1-firmware-integration`, design D9, task 6.1).
//!
//! TIMG0's main watchdog (not TIMG1's: esp-hal 1.3.0 takes that one for its WDT-3.15 cache
//! live-lock workaround, D9), taken from the `TimerGroup` that `main` builds for esp-rtos: a second
//! `TimerGroup::new` would reset the group, timer 0 of esp-rtos included. Stage 0 = system reset,
//! 5 s. It is fed by the main task on core 0, once a second, only while the control turn made
//! progress (`CORE1_ALIVE`) within the last 10 s (`api::supervision`):
//! - core 0 hung (its executor blocked): no feed, a reset within 5 s;
//! - control turn hung (core 1, or the control thread of the single layout, D16): the feed stops
//!   10 s after its last turn at the latest, a reset within 15 s;
//! - a stall of at most 8 s (flash operation, PIN step, test hook) is fed throughout.
//!
//! Armed twice: at 60 s right after `main` builds the timer group ([`arm_for_boot`], so a boot
//! that hangs before the network tasks run is reset too), then at 5 s by [`supervise`] once every
//! task is spawned. Cancellation: none, the loop never ends. Reboot: the watchdog is disabled by
//! `esp_hal::init` and armed again here; the reset cause of the last reset is logged at boot.

use core::sync::atomic::Ordering;

use api::supervision::ControlProgress;
use embassy_time::{Duration, Instant, Timer};
use esp_hal::peripherals::TIMG0;
use esp_hal::timer::timg::{MwdtStage, MwdtStageAction, Wdt};
use log::{info, warn};

use crate::shared::CORE1_ALIVE;

const TIMEOUT_MS: u64 = 5000;
#[cfg(not(feature = "emu-console-uart0"))]
const BOOT_TIMEOUT_MS: u64 = 60_000;
const FEED_PERIOD: Duration = Duration::from_secs(1);

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// The cause of the last reset, as the chip's code.
pub fn reset_cause() -> u8 {
    esp_hal::system::reset_reason().map_or(0, |r| r as u8)
}

/// Logs the cause of the last reset, at boot (the codes are the same on esp32 and esp32s3 for the
/// three named here). A panic and a requested restart both end in `software_reset()`, so they log
/// the same software cause (D9). A number, not the enum's `Debug`: its table of names is
/// relocated data, 152 B of `.data` on the classic chip, taken from the core-0 stack (D14).
pub fn log_reset_cause() {
    info!(
        "reset cause: {} (1 power-on, 3 software: restart or panic, 7 TIMG0 watchdog)",
        reset_cause()
    );
}

/// Arms the watchdog with `timeout_ms` (stage 0 = system reset), the counter starting from zero.
///
/// Fed and disabled before the new prescaler and limit are written (safety review of 1eb2763):
/// re-arming from the 60 s boot setting to 5 s with the counter still running from boot would
/// otherwise compare a boot of more than 10 s against the new limit, and whether that resets at
/// once depends on the hardware's compare.
fn arm(wdt: &mut Wdt<TIMG0<'static>>, timeout_ms: u64) {
    wdt.feed();
    wdt.disable();
    wdt.set_timeout(
        MwdtStage::Stage0,
        esp_hal::time::Duration::from_millis(timeout_ms),
    );
    wdt.enable();
    // `enable` already sets it (esp-hal 1.2.3 and 1.3.0); said here so it does not depend on that.
    wdt.set_stage_action(MwdtStage::Stage0, MwdtStageAction::ResetSystem);
    wdt.feed();
}

/// Boot budget (safety review of 6.1): from right after the timer group is built until
/// `supervise` takes over, the boot (storage, first-boot format, radio start) must end within
/// [`BOOT_TIMEOUT_MS`] or the watchdog resets the unit. Register writes only. Not on the esp32 `emu`
/// image (`emu-console-uart0`), whose boot never ends: esp-emu never returns from
/// `WifiController::new` there. The worst real boot time against this budget is L3 (task 9.4).
#[cfg(not(feature = "emu-console-uart0"))]
pub fn arm_for_boot(wdt: &mut Wdt<TIMG0<'static>>) {
    arm(wdt, BOOT_TIMEOUT_MS);
}

/// Arms the watchdog for running and feeds it for the life of the firmware (module doc).
pub async fn supervise(mut wdt: Wdt<TIMG0<'static>>) -> ! {
    arm(&mut wdt, TIMEOUT_MS);
    let mut last_fed_ms = now_ms();
    let mut progress = ControlProgress::new(last_fed_ms, CORE1_ALIVE.load(Ordering::Acquire));
    info!("watchdog: armed, {} ms", TIMEOUT_MS);
    loop {
        Timer::after(FEED_PERIOD).await;
        let now = now_ms();
        // The 1 s supervisor tick of the console option (`m1-debug-console` D4).
        crate::console_path::supervise(now);
        if progress.tick(now, CORE1_ALIVE.load(Ordering::Acquire)) {
            wdt.feed();
            last_fed_ms = now;
        } else {
            // At most five lines before the reset: the L2 oracle for the reset's time.
            warn!(
                "watchdog: no control turn for {} ms, not fed for {} ms",
                progress.stalled_ms(now),
                now.saturating_sub(last_fed_ms)
            );
        }
    }
}
