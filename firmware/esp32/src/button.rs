//! The button of the Wi-Fi board (change `m4-physical-recovery`, design D1, D2): GPIO0, pressed =
//! low, sampled every [`SAMPLE_MS`]. The gesture is `evse_core::board_button`; this task gives it
//! the levels, leaves its stage for the `led` task and hands what it asks for on.
//!
//! Only an image with `cfg(button_driver)` (`build.rs`: every classic ESP32 image for hardware)
//! configures the pin, after start: GPIO0 also selects the boot mode. The other test images take a
//! simulated level from `POST /debug/button`; the other images see a button that is never pressed.
//!
//! The `button` task runs on core 0 and waits for nothing but its timer.

use core::sync::atomic::{AtomicU8, Ordering};

use embassy_time::{Instant, Timer};
use evse_core::board_button::{BoardButton, Gesture, ResetGesture, Stage};
use log::{info, warn};

use crate::shared::SLOTS;
use crate::{restart, wifi};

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
            Some(Gesture::FactoryReset(gesture)) => factory_reset(gesture),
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

/// The one place where the reset gesture arrives: `api::reset::board::BoardReset` takes it here
/// (design D3, tasks group 3).
fn factory_reset(_gesture: ResetGesture) {
    warn!("button: factory reset gesture, not handled by this version");
}
