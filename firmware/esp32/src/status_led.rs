//! The status LEDs of the Wi-Fi board (change `m4-status-led`, design D1, D3, D8): 14 WS2812 on
//! GPIO17, driven by the RMT. What they show is `evse_core::status_led`; this module only gathers
//! its inputs and renders its output.
//!
//! The `led` task runs on core 0 in every image, every [`TICK_MS`]. It sends a frame when
//! what the LEDs show changes, and the same one again every second: they send nothing back, and a
//! lost frame would leave a wrong colour for a whole fault. Only an image with `cfg(led_driver)`
//! (`build.rs`: the hardware release image) owns the RMT and GPIO17: an emulator image has RAPI on
//! that pin (`board`). Test images log each change of colour, effect or brightness, never a blink.
//!
//! The driver: one pulse code per bit and six RAM blocks, so that a whole frame is in the RMT
//! before it starts (no refill, no interrupt), and the blocking `transmit`: about 0.42 ms. A driver
//! that does not start, or a cut frame, is logged once and changes nothing else. A `transmit` that
//! never ends stops core 0, and the watchdog restarts Nova.
//!
//! Cancellation: the task never ends. Reboot: the LEDs keep their last frame through a reset, so
//! the task runs a red, green and blue test and then always sends the first state.

use core::sync::atomic::{AtomicBool, Ordering};

use embassy_time::{Instant, Timer};
use evse_core::charger::ChargeStatus;
use evse_core::status_led::{Inputs, Network, Settings, StatusLed, TICK_MS, dim};
#[cfg(feature = "test-hooks")]
use log::info;

use crate::config_task::read_config;
use crate::shared::published_charger;
use crate::wifi;

/// A press of the front button or a new warning that the task has not seen yet: set by the
/// `events` task, the one reader of `EVENTS`, taken here.
pub static WAKE: AtomicBool = AtomicBool::new(false);

/// How long each colour of the start test stays: the three stay under 1500 ms.
const TEST_STEP_MS: u64 = 400;
/// An unchanged frame is sent again after this many ticks: every second.
const REPEAT_TICKS: u32 = 4;
/// Red, green, blue.
const TEST: [[u8; 3]; 3] = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];

#[cfg(led_driver)]
pub use driver::Hardware;
/// This image has no driver: the task owns nothing.
#[cfg(not(led_driver))]
pub struct Hardware;

#[cfg(led_driver)]
mod driver {
    use esp_hal::Blocking;
    use esp_hal::gpio::Level;
    use esp_hal::peripherals::{GPIO17, RMT, RMT_CH0, RMT_CH1, RMT_CH2, RMT_CH3, RMT_CH4, RMT_CH5};
    use esp_hal::rmt::{PulseCode, Rmt, RmtConfig, TxChannel, TxConfig};
    use esp_hal::time::Rate;
    use log::warn;

    const LEDS: usize = 14;
    const BITS: usize = 24;
    /// 25 ns a tick.
    const TICK_RATE_MHZ: u32 = 40;
    /// 400 ns high, 850 ns low.
    const ZERO: PulseCode = PulseCode::new(Level::High, 16, Level::Low, 34);
    /// 800 ns high, 450 ns low.
    const ONE: PulseCode = PulseCode::new(Level::High, 32, Level::Low, 18);

    /// Channel 0 with the RAM of the five that follow it: 384 codes, for the 336 of a frame and
    /// the end marker.
    pub type Blocks = (
        RMT_CH0<'static>,
        RMT_CH1<'static>,
        RMT_CH2<'static>,
        RMT_CH3<'static>,
        RMT_CH4<'static>,
        RMT_CH5<'static>,
    );

    pub struct Hardware {
        pub rmt: RMT<'static>,
        pub blocks: Blocks,
        pub pin: GPIO17<'static>,
    }

    pub struct Strip<'d> {
        /// `None`: the driver did not start.
        channel: Option<TxChannel<'d, Blocking>>,
        cut_logged: bool,
    }

    /// The RMT, to be kept beside the [`Strip`] that borrows it.
    pub fn start(rmt: RMT<'static>) -> Option<Rmt<'static, Blocking>> {
        Rmt::new(rmt, RmtConfig::default()).ok()
    }

    impl<'d> Strip<'d> {
        /// The line is low from here on.
        pub fn new(
            rmt: Option<&'d Rmt<'static, Blocking>>,
            blocks: Blocks,
            pin: GPIO17<'static>,
        ) -> Self {
            let config = TxConfig::default().with_tick_rate(Rate::from_mhz(TICK_RATE_MHZ));
            let channel = rmt
                .and_then(|rmt| rmt.tx_channel(blocks, config).ok())
                .map(|channel| channel.with_pin(pin));
            if channel.is_none() {
                warn!("led: the driver did not start");
            }
            Strip {
                channel,
                cut_logged: false,
            }
        }

        /// Every LED at `rgb`, sent green first. Not `async` and never inlined: the frame
        /// (1,344 B) is on the stack for this call only, never in the task's state.
        #[inline(never)]
        pub fn show(&mut self, [r, g, b]: [u8; 3]) {
            let Some(channel) = self.channel.as_mut() else {
                return;
            };
            let bits = u32::from_be_bytes([0, g, r, b]);
            let mut frame = [ZERO; LEDS * BITS];
            for (i, code) in frame.iter_mut().enumerate() {
                if bits & (1 << (BITS - 1 - i % BITS)) != 0 {
                    *code = ONE;
                }
            }
            if channel.transmit(&frame).is_err() && !self.cut_logged {
                self.cut_logged = true;
                warn!("led: a frame was cut");
            }
        }
    }
}

#[embassy_executor::task]
pub async fn led_task(hardware: Hardware) -> ! {
    #[cfg(led_driver)]
    {
        let driver::Hardware { rmt, blocks, pin } = hardware;
        let rmt = driver::start(rmt);
        let mut strip = driver::Strip::new(rmt.as_ref(), blocks, pin);
        run(move |rgb| strip.show(rgb)).await
    }
    #[cfg(not(led_driver))]
    {
        let Hardware = hardware;
        run(|_| ()).await
    }
}

/// The settings in force: a PUT's once it is stored.
fn settings() -> Settings {
    read_config(|c| c.system().led).unwrap_or_default()
}

fn inputs() -> Inputs {
    // The snapshot first, then the time: its age is never negative.
    let charger = published_charger();
    let state_age_ms = charger.map_or(0, |(_, _, read_at_ms)| {
        Instant::now().as_millis().saturating_sub(read_at_ms)
    });
    let (status, controller_fault) = charger.map_or(
        (ChargeStatus::Unknown, false),
        |(status, controller_fault, _)| (status, controller_fault),
    );
    let network = if wifi::station_up() {
        Network::Connected
    } else if wifi::ap_running() {
        Network::AccessPoint
    } else {
        Network::Joining
    };
    Inputs {
        status,
        controller_fault,
        state_age_ms,
        network,
        settings: settings(),
        wake: WAKE.swap(false, Ordering::Relaxed),
    }
}

/// The start test, then the state for ever. `show` sends one colour to every LED.
async fn run(mut show: impl FnMut([u8; 3])) -> ! {
    // A WS2812 takes a new frame once the line was low for 280 us.
    Timer::after_millis(1).await;
    let brightness_pct = settings().brightness_pct;
    for rgb in TEST {
        #[cfg(feature = "test-hooks")]
        info!("led: test rgb={:?} brightness={}", rgb, brightness_pct);
        show(dim(rgb, brightness_pct));
        Timer::after_millis(TEST_STEP_MS).await;
    }
    let mut light = StatusLed::new();
    let mut shown = None;
    #[cfg(feature = "test-hooks")]
    let mut logged = None;
    let mut tick = 0u32;
    loop {
        let output = light.update(Instant::now().as_millis(), &inputs());
        #[cfg(feature = "test-hooks")]
        if logged != Some(output) {
            logged = Some(output);
            info!(
                "led: colour={:?} effect={:?} brightness={}",
                output.colour, output.effect, output.brightness_pct
            );
        }
        let rgb = output.rgb(tick);
        if shown != Some(rgb) || tick.is_multiple_of(REPEAT_TICKS) {
            shown = Some(rgb);
            show(rgb);
        }
        tick = tick.wrapping_add(1);
        // Not a `Ticker`: after a long flash operation it would send frames back to back, and
        // the LEDs would take them for one.
        Timer::after_millis(TICK_MS).await;
    }
}
