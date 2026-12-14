//! Test images only (feature `fail-boot`, `NOVA_IMAGE=test`): panic a set time after start, so an
//! image that never reaches the 30 s healthy mark (design D9 of `m1-firmware-integration`) can be
//! installed to see whether the unit comes back (change `m1-ota`, task 3.0 and 3.6, design D7). The delay
//! is fixed at build time (`NOVA_FAIL_BOOT_S`, `build.sh --fail-boot <s>`, decimals allowed:
//! `0.5`); `custom_halt` then resets the chip like any other panic.
//!
//! Two shapes. The default is a task, so the panic comes after the early invalidating write of
//! `validity::self_mark_at_boot` (the previous image then boots). With `NOVA_FAIL_BOOT_EARLY=1`
//! (`build.sh --fail-boot-early`) [`before_self_mark`] spins in `storage::boot` and panics **before**
//! that write and before the first target: the residual of design D5 and D7 (the entry stays
//! bootable, so the boots loop, none of them sending a heartbeat pulse).

use embassy_time::{Duration, Timer};
use log::warn;

/// build.rs has already checked that `NOVA_FAIL_BOOT_MS` is 1..=3,600,000.
const DELAY_MS: u64 = match u64::from_str_radix(env!("NOVA_FAIL_BOOT_MS"), 10) {
    Ok(ms) => ms,
    Err(_) => panic!("NOVA_FAIL_BOOT_MS is not a number"),
};
const EARLY: bool = matches!(env!("NOVA_FAIL_BOOT_EARLY").as_bytes(), b"1");

/// Called by `storage::boot` just before the self-mark: the early shape panics here, after
/// `DELAY_MS` of uptime (a spin: no executor runs yet).
pub fn before_self_mark() {
    if EARLY {
        while esp_hal::time::Instant::now()
            .duration_since_epoch()
            .as_millis()
            < DELAY_MS
        {}
        panic!("fail-boot feature: rollback test image (before the self-mark)");
    }
}

#[embassy_executor::task]
pub async fn fail_boot_task() {
    if EARLY {
        return;
    }
    warn!(
        "fail-boot: this image panics on purpose {DELAY_MS} ms after start (rollback test image)"
    );
    Timer::after(Duration::from_millis(DELAY_MS)).await;
    warn!("fail-boot: panicking now");
    panic!("fail-boot feature: rollback test image");
}
