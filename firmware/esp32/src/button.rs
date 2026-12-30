//! The button of the Wi-Fi board (change `m4-physical-recovery`, design D1 to D3): GPIO0, pressed =
//! low, sampled every [`SAMPLE_MS`]. The gesture is `evse_core::board_button`; this task gives it
//! the levels, leaves its stage for the `led` task and hands what it asks for on.
//!
//! Only an image with `cfg(button_driver)` (`build.rs`: every classic ESP32 image for hardware)
//! configures the pin, after start: GPIO0 also selects the boot mode. The other test images take a
//! simulated level from `POST /debug/button`; the other images see a button that is never pressed.
//!
//! The `button` task runs on core 0 and waits for nothing but its timer. It never ends. It owns the
//! reset from the board ([`factory_reset`]) until the erase is ordered: a restart before that forgets
//! it, and with it the latch.

use core::sync::atomic::{AtomicU8, Ordering};

use api::reset::board::{BoardReset, Reading, Refusal, SETTLE_EVERY_MS, Turn, Unit};
use config::PinStatus;
use embassy_time::{Instant, Timer};
use evse_core::board_button::{BoardButton, Gesture, ResetGesture, Stage};
use log::{info, warn};
use rapi::link::Snapshot as LinkSnapshot;

use crate::config_task::{CONFIG_WAKE, read_config};
use crate::shared::{SLOTS, SNAPSHOT, StatusReading, status_reading};
use crate::{command_queue, console_path, ota, restart, storage, wifi};

/// The level is read this often.
const SAMPLE_MS: u64 = 20;

/// The stage of the gesture under way, as `stage as u8 + 1`; 0 for none.
static STAGE: AtomicU8 = AtomicU8::new(0);

/// What the person at the button is to be shown, as of the last sample.
pub fn stage() -> Option<Stage> {
    match STAGE.load(Ordering::Relaxed) {
        1 => Some(Stage::Access),
        2 => Some(Stage::Reset),
        3 => Some(Stage::Confirm),
        _ => None,
    }
}

#[cfg(button_driver)]
pub struct Hardware {
    pub pin: esp_hal::peripherals::GPIO0<'static>,
}

/// This image has no button: the task owns nothing.
#[cfg(not(button_driver))]
pub struct Hardware;

#[embassy_executor::task]
pub async fn button_task(hardware: Hardware) -> ! {
    #[cfg(button_driver)]
    {
        use esp_hal::gpio::{Input, InputConfig, Pull};
        let pin = Input::new(hardware.pin, InputConfig::default().with_pull(Pull::Up));
        run(move || pin.is_low()).await
    }
    #[cfg(not(button_driver))]
    {
        let Hardware = hardware;
        #[cfg(feature = "test-hooks")]
        let pressed = crate::hooks::button_pressed;
        #[cfg(not(feature = "test-hooks"))]
        let pressed = || false;
        run(pressed).await
    }
}

async fn run(mut pressed: impl FnMut() -> bool) -> ! {
    let mut button = BoardButton::new();
    loop {
        let now_ms = Instant::now().as_millis();
        let gesture = button.sample(now_ms, pressed());
        let stage = button.stage();
        let code = stage.map_or(0, |stage| stage as u8 + 1);
        if STAGE.swap(code, Ordering::Relaxed) != code {
            #[cfg(feature = "test-hooks")]
            info!("button: stage {stage:?}");
        }
        match gesture {
            Some(Gesture::Access) => access(now_ms),
            Some(Gesture::FactoryReset(gesture)) => factory_reset(gesture).await,
            None => {}
        }
        Timer::after_millis(SAMPLE_MS).await;
    }
}

/// Asks the `wifi` task for the access point, unless an update, a reset or a restart is under way
/// (the task asks again when it applies the request).
fn access(now_ms: u64) {
    if restart::requested() || SLOTS.is_held() {
        info!("button: access point ignored: an update, a reset or a restart is under way");
        return;
    }
    info!("button: access point asked");
    wifi::request_access(now_ms);
}

/// The reset that the gesture asks for, to its verdict (`api::reset::board`, design D3): 11 s at
/// most, without a sample meanwhile, so a gesture made then is lost and the next one needs a new
/// stable release.
async fn factory_reset(gesture: ResetGesture) {
    let mut verdict = begin(gesture);
    if verdict.is_ok() {
        info!("button: factory reset started, mode Off queued");
    }
    loop {
        match verdict {
            Ok(Some(flow)) => {
                Timer::after_millis(SETTLE_EVERY_MS).await;
                verdict = settle(flow);
            }
            Ok(None) => return,
            Err(refusal) => {
                warn!("button: factory reset refused ({refusal:?}), nothing erased");
                return;
            }
        }
    }
}

/// `None`: the erase is ordered. The refused flow is dropped, which releases the latch.
type Verdict = Result<Option<BoardReset<'static>>, Refusal>;

// The two are plain functions: a link snapshot stays on the stack, never in the task's future.
#[inline(never)]
fn begin(gesture: ResetGesture) -> Verdict {
    let unit = Unit {
        storage_read_only: storage::read_only(),
        pin: read_config(|c| c.pin_status()).unwrap_or(PinStatus::RecoveryRequired),
    };
    let reading = status_reading();
    // After the reading, which must not be later than the time it is judged at.
    let now_ms = Instant::now().as_millis();
    let link = reading.link_snapshot();
    let (flow, queued) = BoardReset::begin(gesture, unit, judged(&reading, &link), now_ms, &SLOTS)?;
    if !command_queue::queue(queued) {
        return Err(Refusal::Busy);
    }
    Ok(Some(flow))
}

#[inline(never)]
fn settle(flow: BoardReset<'static>) -> Verdict {
    // `None` only before core 1's first publish.
    let snapshot = SNAPSHOT.lock(|s| s.get()).ok_or(Refusal::LinkNotUp)?;
    let reading = status_reading();
    let now_ms = Instant::now().as_millis();
    let link = reading.link_snapshot();
    let turn = flow.settle(
        &snapshot,
        judged(&reading, &link),
        now_ms,
        ota::request_status,
    )?;
    match turn {
        Turn::Wait(flow) => Ok(Some(flow)),
        Turn::Accepted(order) => {
            // As for the HTTP reset (`reset_path`), and without an `.await` from the proof on.
            console_path::factory_reset_accepted();
            drop(order); // latch → Erasing
            CONFIG_WAKE.signal(());
            info!("button: factory reset accepted, erase ordered");
            Ok(None)
        }
    }
}

fn judged<'a>(reading: &StatusReading, link: &'a LinkSnapshot) -> Reading<'a> {
    Reading {
        link,
        health: reading.health,
        max_age_ms: reading.max_age_ms,
        answered: reading.answered,
    }
}
