//! The badge reader (change `m4-rfid`, design D7): a task of the core 0 executor that polls the
//! reader, tells control that it answers (`shared::rfid_polled`) and hands every new presentation
//! of a badge to [`presented`]. Control has its own executor and never waits for it.
//!
//! The reader of an image:
//! - `cfg(rfid_driver)` (`build.rs`: the classic ESP32, not the emulator image): the PN532 on I2C0,
//!   SDA GPIO21, SCL GPIO22, at 100 kHz;
//! - a test image without it: a simulated one, driven by `POST /debug/rfid` (`sim`);
//! - an esp32s3 release image: none (it has no GPIO22), so no reader ever answers.
//!
//! A poll is never dropped and a transfer never wrapped in a timeout (`with_timeout`, `select`): a
//! dropped transfer clears the bus while blocking its caller up to 50 ms. The bus bounds each
//! transaction itself, and after a bus error the next try is [`RETRY_MS`] later, so that a stuck
//! line blocks core 0 once each time. Each transfer holds `reader_bus`, so no reset nor flash
//! operation cuts it.
//!
//! Badge numbers are private: none reaches a log.

use badge_reader::{BadgeNumber, BadgeReader, FAILED_AFTER_MS, PresentationFilter};
use embassy_time::{Duration, Instant, Timer};
use log::{info, warn};

use crate::rfid_path;
use crate::shared::{rfid_polled, rfid_tap};

/// Between the starts of two polls, unless one takes longer. Goes with `badge_reader::CLEAR_SPAN_MS`:
/// slower without it, a few missed reads would count a held badge twice.
const POLL_MS: u64 = 500;
/// After a bus error, whose recovery may block its caller.
const RETRY_MS: u64 = 5_000;

// Each pair is one number, kept by two crates.
const _: () = assert!(FAILED_AFTER_MS == evse_core::charger::READER_MAX_SILENCE_MS);
const _: () = assert!(badge_reader::MAX_NUMBER_BYTES == config::BADGE_NUMBER_MAX);

#[cfg(not(any(rfid_driver, feature = "test-hooks")))]
pub use absent::Hardware;
#[cfg(not(any(rfid_driver, feature = "test-hooks")))]
use absent::open;
#[cfg(rfid_driver)]
pub use pn532::Hardware;
#[cfg(rfid_driver)]
use pn532::open;
#[cfg(all(feature = "test-hooks", not(rfid_driver)))]
pub use sim::Hardware;
#[cfg(all(feature = "test-hooks", not(rfid_driver)))]
use sim::open;

#[embassy_executor::task]
pub async fn rfid_task(hardware: Hardware) {
    let Some(reader) = open(hardware) else {
        return;
    };
    run(reader).await
}

async fn run<R: BadgeReader>(mut reader: R) -> ! {
    let mut filter = PresentationFilter::new();
    // The last completed poll (the start before the first), and whether its age was logged.
    let mut answered_ms = Instant::now().as_millis();
    let mut failed = false;
    loop {
        let started = Instant::now();
        let poll = reader.poll().await;
        let now_ms = Instant::now().as_millis();
        let mut next = started + Duration::from_millis(POLL_MS);
        match &poll {
            Ok(_) => {
                // Before any tap: control starts nothing on a reader it believes failed.
                rfid_polled();
                answered_ms = now_ms;
                if core::mem::take(&mut failed) {
                    info!("rfid: the reader answers");
                }
            }
            Err(error) => {
                // Once per failure, and nothing for one that a retry ends.
                if !failed && now_ms.saturating_sub(answered_ms) > FAILED_AFTER_MS {
                    failed = true;
                    warn!("rfid: the reader failed: {:?}", error);
                    #[cfg(rfid_driver)]
                    pn532::log_lines();
                }
                if R::is_bus_error(error) {
                    next = Instant::now() + Duration::from_millis(RETRY_MS);
                }
            }
        }
        rfid_path::tick();
        // Every poll, also during a scan: a badge already lying there neither enrols nor taps.
        if let Some(number) = filter.observe(&poll, now_ms) {
            presented(&number);
        }
        Timer::at(next).await;
    }
}

/// A new presentation of a badge (design D6): the running scan's, else a tap. Never both.
fn presented(number: &BadgeNumber) {
    if rfid_path::taken(number.as_bytes()) {
        info!("rfid: badge presented to the addition");
        return;
    }
    let known = rfid_tap(number.as_bytes());
    info!("rfid: badge presented, known: {known}");
}

#[cfg(rfid_driver)]
mod pn532 {
    use badge_reader::{BusLines, Pn532, end_transfer};
    use embassy_time::Delay;
    use embedded_hal_async::i2c::{ErrorType, I2c as AsyncI2c, Operation};
    use esp_hal::Async;
    use esp_hal::delay::Delay as BusyDelay;
    use esp_hal::gpio::{DriveMode, Flex, OutputConfig, Pin, Pull};
    use esp_hal::i2c::master::{Config, Error, I2c, SoftwareTimeout};
    use esp_hal::peripherals::{GPIO, GPIO21, GPIO22, I2C0};
    use esp_hal::time::{Duration, Rate};
    use log::warn;

    use crate::reader_bus;

    pub struct Hardware {
        pub i2c: I2C0<'static>,
        pub sda: GPIO21<'static>,
        pub scl: GPIO22<'static>,
    }

    /// The bus, held for the whole of each transfer (`reader_bus`).
    pub struct WholeTransfers(I2c<'static, Async>);

    impl ErrorType for WholeTransfers {
        type Error = Error;
    }

    impl AsyncI2c for WholeTransfers {
        async fn transaction(
            &mut self,
            address: u8,
            operations: &mut [Operation<'_>],
        ) -> Result<(), Error> {
            let _bus = reader_bus::transfer().await;
            AsyncI2c::transaction(&mut self.0, address, operations).await
        }
    }

    /// The lines before the I2C controller takes them, for `end_transfer` at 100 kHz.
    struct Lines<'d> {
        sda: Flex<'d>,
        scl: Flex<'d>,
    }

    /// An open-drain line, left high: set high first, so it never goes low on the way.
    fn released<'d>(pin: impl Pin + 'd) -> Flex<'d> {
        let mut line = Flex::new(pin);
        line.set_high();
        line.apply_output_config(
            &OutputConfig::default()
                .with_drive_mode(DriveMode::OpenDrain)
                .with_pull(Pull::Up),
        );
        line.set_input_enable(true);
        line.set_output_enable(true);
        line
    }

    impl BusLines for Lines<'_> {
        fn set_scl(&mut self, released: bool) {
            self.scl.set_level(released.into());
        }

        fn set_sda(&mut self, released: bool) {
            self.sda.set_level(released.into());
        }

        fn scl_is_high(&mut self) -> bool {
            self.scl.is_high()
        }

        fn sda_is_high(&mut self) -> bool {
            self.sda.is_high()
        }

        fn half_period(&mut self) {
            BusyDelay::new().delay_micros(5);
        }
    }

    /// The levels of both lines, between two transfers: one that is low is held by the reader.
    pub fn log_lines() {
        let levels = GPIO::regs().in_().read().bits();
        let level = |pin: u32| {
            if levels >> pin & 1 == 1 {
                "high"
            } else {
                "low"
            }
        };
        warn!("rfid: bus lines: SDA {}, SCL {}", level(21), level(22));
    }

    /// Called from the task: `into_async` binds the bus interrupt to the core that runs it.
    pub fn open(mut hardware: Hardware) -> Option<Pn532<WholeTransfers, Delay>> {
        // A panic, the watchdog or an older image may have cut a transfer. Under 1 ms, 5 ms when
        // the clock is held.
        let mut lines = Lines {
            sda: released(hardware.sda.reborrow()),
            scl: released(hardware.scl.reborrow()),
        };
        if end_transfer(&mut lines).is_err() {
            warn!("rfid: the clock line of the reader is held low");
        }
        // Without a software timeout a transfer of esp-hal has none. Far above the 6 ms of the longest
        // one: esp-hal clears the bus after it with a STOP that may fall in the middle of a byte, so
        // it must only come for a stuck line. `reader_bus` counts on it.
        let config = Config::default()
            .with_frequency(Rate::from_khz(100))
            .with_software_timeout(SoftwareTimeout::Transaction(Duration::from_millis(100)));
        match I2c::new(hardware.i2c, config) {
            Ok(i2c) => {
                let i2c = i2c.with_sda(hardware.sda).with_scl(hardware.scl);
                Some(Pn532::new(WholeTransfers(i2c.into_async()), Delay))
            }
            Err(error) => {
                warn!("rfid: the bus did not start: {:?}", error);
                None
            }
        }
    }
}

/// The simulated reader of the test images: what `POST /debug/rfid` (`hooks.rs`) puts in front of
/// it. Never in a release image (`test-hooks`).
#[cfg(all(feature = "test-hooks", not(rfid_driver)))]
pub mod sim {
    use core::cell::Cell;

    use badge_reader::{BadgeNumber, BadgeReader};
    use embassy_sync::blocking_mutex::Mutex;
    use embassy_time::Timer;

    use crate::raw_lock::CriticalSectionRawMutex as CS;
    use crate::reader_bus;

    /// How long a transfer on a stuck line lasts before its timeout, and how long the clearing of
    /// the bus then blocks (the real driver's two bounds).
    const STUCK_MS: u32 = 50;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum State {
        /// Polls complete.
        Ok,
        /// A stuck line: every poll fails, after blocking its caller as the clearing of the bus does.
        Failed,
        /// The poll under way does not end, nor its transfer.
        Stalled,
    }

    static SIM: Mutex<CS, Cell<(State, Option<BadgeNumber>)>> =
        Mutex::new(Cell::new((State::Ok, None)));

    pub fn set(state: State, badge: Option<BadgeNumber>) {
        SIM.lock(|s| s.set((state, badge)));
    }

    pub struct Hardware;

    pub struct Reader;

    #[derive(Debug)]
    pub struct StuckLine;

    pub fn open(Hardware: Hardware) -> Option<Reader> {
        Some(Reader)
    }

    impl BadgeReader for Reader {
        type Error = StuckLine;

        fn is_bus_error(_: &StuckLine) -> bool {
            true
        }

        async fn poll(&mut self) -> Result<Option<BadgeNumber>, StuckLine> {
            let _bus = reader_bus::transfer().await;
            loop {
                match SIM.lock(Cell::get) {
                    (State::Ok, badge) => return Ok(badge),
                    (State::Failed, _) => {
                        Timer::after_millis(STUCK_MS.into()).await;
                        // A spin on purpose: what the network has to bear.
                        esp_hal::delay::Delay::new().delay_millis(STUCK_MS);
                        return Err(StuckLine);
                    }
                    (State::Stalled, _) => Timer::after_millis(STUCK_MS.into()).await,
                }
            }
        }
    }
}

/// An esp32s3 release image: no reader.
#[cfg(not(any(rfid_driver, feature = "test-hooks")))]
mod absent {
    use badge_reader::{BadgeNumber, BadgeReader};

    pub struct Hardware;

    pub struct Reader;

    #[derive(Debug)]
    pub struct NoReader;

    pub fn open(Hardware: Hardware) -> Option<Reader> {
        Some(Reader)
    }

    impl BadgeReader for Reader {
        type Error = NoReader;

        fn is_bus_error(_: &NoReader) -> bool {
            true
        }

        async fn poll(&mut self) -> Result<Option<BadgeNumber>, NoReader> {
            Err(NoReader)
        }
    }
}
