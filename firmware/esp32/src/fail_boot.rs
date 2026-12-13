//! Test images only (feature `fail-boot`, `NOVA_IMAGE=test`): panic a set number of seconds after
//! start, so an image that never reaches the 30 s healthy mark (design D9 of
//! `m1-firmware-integration`) can be installed to see whether the bootloader rolls back
//! (change `m1-ota`, task 3.0, design D7). The delay is fixed at build time (`NOVA_FAIL_BOOT_S`,
//! `build.sh --fail-boot <s>`); `custom_halt` then resets the chip like any other panic.

use embassy_time::{Duration, Timer};
use log::warn;

/// build.rs has already checked that `NOVA_FAIL_BOOT_S` is 1..=3600.
const DELAY_S: u64 = match u64::from_str_radix(env!("NOVA_FAIL_BOOT_S"), 10) {
    Ok(seconds) => seconds,
    Err(_) => panic!("NOVA_FAIL_BOOT_S is not a number"),
};

#[embassy_executor::task]
pub async fn fail_boot_task() {
    warn!("fail-boot: this image panics on purpose {DELAY_S} s after start (rollback test image)");
    Timer::after(Duration::from_secs(DELAY_S)).await;
    warn!("fail-boot: panicking now");
    panic!("fail-boot feature: rollback test image");
}
