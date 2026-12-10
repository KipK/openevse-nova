//! The restart service (change `m1-firmware-integration`, design D5 "Restart"; task 2.4 for the
//! request after a completed factory reset; the panic path, the `reset::restart` token and the
//! L2 scenarios are task 6.2).
//!
//! On a request it notes `t_req`, asks core 1 for a publish now (`PUBLISH_REQ`, `CORE1_WAKE`),
//! then waits, at most [`RESTART_WAIT_MS`] in total, until (1) the `config` task has taken a
//! snapshot read at or after `t_req` (`CONFIG_OBSERVED_AT`), (2) no configuration `Op` is in
//! flight and (3) no user write is due (`ConfigManager::user_write_due`), then resets. Why: a
//! mode Off answered 200 must reach flash first, or the stored Normal would resume after the
//! dwell. Past the bound it resets anyway, as a power cut would (`settings_not_saved` was shown).
//!
//! Core 0 only. Cancellation: none, the reset ends everything. Reboot: the request is not kept.

use core::sync::atomic::Ordering;

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex as CS;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer};
use log::{info, warn};

use crate::config_task::{OP_IN_FLIGHT, with_config};
use crate::shared::{CONFIG_OBSERVED_AT, CORE1_WAKE, PUBLISH_REQ};

/// Longest wait for the configuration to settle before the reset.
pub const RESTART_WAIT_MS: u64 = 2000;
const POLL: Duration = Duration::from_millis(10);
/// Time for the console drain to print the last line before the reset.
const LOG_FLUSH: Duration = Duration::from_millis(50);

static RESTART: Signal<CS, ()> = Signal::new();

/// Ask for a restart (once is enough; later requests change nothing).
pub fn request() {
    RESTART.signal(());
}

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// `CONFIG_OBSERVED_AT` holds the low 32 bits of a snapshot's `read_at_ms`: compared with
/// wrapping arithmetic, valid while the two are less than 24 days apart.
fn observed_since(t_req_ms: u64) -> bool {
    let observed = CONFIG_OBSERVED_AT.load(Ordering::Acquire);
    (observed.wrapping_sub(t_req_ms as u32) as i32) >= 0
}

/// The three conditions of the module doc. It does not look at a factory reset: a restart
/// requested while `is_resetting() && !reset_complete()` would cut the erase sequence. Today only
/// the completed reset requests one; task 6.2 must refuse or hold any other request while a
/// reset runs (safety review of 2.4).
fn settled(t_req_ms: u64) -> bool {
    observed_since(t_req_ms)
        && !OP_IN_FLIGHT.load(Ordering::Acquire)
        && !with_config(|c| c.user_write_due(now_ms())).unwrap_or(false)
}

#[embassy_executor::task]
pub async fn restart_task() -> ! {
    RESTART.wait().await;
    let t_req = now_ms();
    PUBLISH_REQ.store(true, Ordering::Release);
    CORE1_WAKE.signal(());
    let give_up = t_req.saturating_add(RESTART_WAIT_MS);
    loop {
        let now = now_ms();
        if settled(t_req) {
            info!(
                "restart: configuration settled after {} ms, restarting",
                now.saturating_sub(t_req)
            );
            break;
        }
        if now >= give_up {
            warn!(
                "restart: configuration not settled after {} ms, restarting anyway",
                RESTART_WAIT_MS
            );
            break;
        }
        Timer::after(POLL).await;
    }
    Timer::after(LOG_FLUSH).await;
    esp_hal::system::software_reset()
}
