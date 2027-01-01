//! The status LEDs of the Wi-Fi board (change `m4-status-led`, design D1, D3, D8): 14 WS2812 on
//! GPIO17, driven by the RMT. What they show is `evse_core::status_led`; this module only gathers
//! its inputs and renders its output.
//!
//! The same task makes Nova's text for the controller's display (change `m4-controller-display`,
//! design D7), in every image: `evse_core::screen` from the same publish and the light's output,
//! left with its time in `shared::SCREEN` for the control turn, which hands it to the link. Test
//! images log each change of screen.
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
//! the task runs a red, green and blue test and then always sends the first state. The first screen
//! is made after that test.

use core::sync::atomic::{AtomicBool, Ordering};

use api::state::ScheduleView;
use embassy_time::{Instant, Timer};
use evse_core::charger::RfidAccess;
use evse_core::screen::{self, Facts, ScreenMaker};
use evse_core::status_led::{Inputs, Network, Settings, StatusLed, TICK_MS, dim};
#[cfg(feature = "test-hooks")]
use log::info;
#[cfg(feature = "test-hooks")]
use rapi::link::Screen;

use crate::button;
use crate::config_task::read_config;
use crate::net::{AP_ADDRESS, station_address_seen};
use crate::rfid_path;
use crate::shared::{SCREEN, UNKNOWN_BADGE_AT, published_facts};
use crate::wifi;

/// A press of the front button, a new warning or a badge presented while one is required that the
/// task has not seen yet: set by the `events` task, the one reader of `EVENTS`, and by
/// `shared::rfid_tap`, taken here.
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

/// The light's settings in force: a PUT's once it is stored.
fn settings() -> Settings {
    read_config(|c| c.system().led).unwrap_or_default()
}

/// What one tick looks at: the inputs of the light and of the controller's text, of one publish and
/// one reading of the settings.
fn inputs() -> (Inputs, screen::Inputs) {
    // The publish first, then the time: its age is never negative.
    let published = published_facts();
    let state_age_ms = published.map_or(0, |(_, _, _, read_at_ms)| {
        Instant::now().as_millis().saturating_sub(read_at_ms)
    });
    let (facts, schedule, access) = published.map_or(
        (Facts::UNKNOWN, ScheduleView::EMPTY, RfidAccess::Free),
        |(facts, schedule, access, _)| (facts, schedule, access),
    );
    let network = if wifi::station_up() {
        Network::Connected
    } else if wifi::ap_running() {
        Network::AccessPoint
    } else {
        Network::Joining
    };
    let (settings, text, off_at_rest, session_wh) = read_config(|c| {
        let system = c.system();
        (
            system.led,
            system.display_text,
            system.display_off_at_rest,
            c.energy_meter().session_wh(),
        )
    })
    .unwrap_or_default();
    let recovery = button::stage();
    let light = Inputs {
        status: facts.status,
        controller_fault: facts.controller_fault(),
        vehicle: facts.vehicle,
        state_age_ms,
        network,
        settings,
        wake: WAKE.swap(false, Ordering::Relaxed),
        recovery,
    };
    let screen = screen::Inputs {
        language: text.language(),
        off_at_rest,
        facts,
        state_age_ms,
        boost: schedule.boost.is_some(),
        schedule: schedule.status,
        session_wh,
        address: station_address_seen().or_else(|| wifi::ap_running().then_some(AP_ADDRESS)),
        access,
        unknown_badge_at_ms: UNKNOWN_BADGE_AT.lock(core::cell::Cell::get),
        addition: rfid_path::shown(),
        recovery,
    };
    (light, screen)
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
    let mut maker = ScreenMaker::default();
    let mut shown = None;
    #[cfg(feature = "test-hooks")]
    let mut logged = None;
    #[cfg(feature = "test-hooks")]
    let mut logged_screen = None;
    let mut tick = 0u32;
    loop {
        // The inputs end with this block: borrowed, they would else be kept in the task's state.
        let output = {
            let (light_inputs, screen_inputs) = inputs();
            let now_ms = Instant::now().as_millis();
            let output = light.update(now_ms, &light_inputs);
            let wanted = maker.update(now_ms, &screen_inputs, output);
            SCREEN.lock(|s| s.set(Some((wanted, now_ms))));
            #[cfg(feature = "test-hooks")]
            if logged_screen != Some(wanted) {
                logged_screen = Some(wanted);
                log_screen(wanted, maker.lines());
            }
            output
        };
        #[cfg(feature = "test-hooks")]
        {
            let change = (output.colour, output.effect, output.brightness_pct);
            if logged != Some(change) {
                logged = Some(change);
                info!(
                    "led: colour={:?} effect={:?} brightness={}",
                    output.colour, output.effect, output.brightness_pct
                );
            }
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

/// Test images: who writes the controller's display from now on, and what (the L2 oracle).
#[cfg(feature = "test-hooks")]
fn log_screen(wanted: Screen, [first, second]: [&str; 2]) {
    match wanted {
        Screen::Controller => info!("screen: controller"),
        Screen::Nova(text) => info!(
            "screen: nova colour={} \"{first}\" \"{second}\"",
            text.colour()
        ),
    }
}
