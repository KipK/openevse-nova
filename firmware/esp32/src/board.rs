//! Pin and UART mapping per target: one place to read and to edit.
//!
//! esp32 = classic ESP32, `openevse_wifi_v1` (hardware, 4 MB):
//!   * RAPI (controller) on GPIO1 (TX) / GPIO3 (RX): upstream's `RAPI_PORT=Serial` (UART0 pins,
//!     platformio.ini `[env:openevse_wifi_v1]`). Driven with the UART1 peripheral through the GPIO
//!     matrix, so the code is identical to the esp32s3 build.
//!   * Console log on GPIO16 (TX only) via UART2: upstream's `DEBUG_PORT=Serial1`, `TX1=16`.
//!     Nothing Nova prints ever goes to UART0 (design D9).
//!   * Status LEDs (14 WS2812) on GPIO17, through the RMT: the release image only
//!     (`cfg(led_driver)`, `build.rs`; `status_led`).
//!   * Badge reader (PN532) on I2C0, SDA GPIO21 / SCL GPIO22, 100 kHz, pulled up on the board: every
//!     classic image but the emulator's (`cfg(rfid_driver)`, `build.rs`; `rfid`).
//!   * Board button on GPIO0, pressed = low, pull-up: every classic image but the emulator's
//!     (`cfg(button_driver)`, `build.rs`; `button`). GPIO0 also selects the boot mode, so it is
//!     configured after start only.
//!
//! `emu-console-uart0` (esp-emu only, never flashed on hardware): console on UART0/GPIO1, RAPI on
//! UART1 GPIO17/18, because esp-emu captures only UART0.
//!
//! esp32s3 = L2 emulation build (esp-emu maps UART0 to the console, UART1 to TCP):
//!   * RAPI on UART1: GPIO17 (TX) / GPIO18 (RX), arbitrary free pins.
//!   * Console on UART0 default pins (GPIO43 TX).

pub const RAPI_BAUD: u32 = 115_200;
/// Console UART speed (the emulator image writes through the ROM and needs none).
#[cfg(not(feature = "emu-console-uart0"))]
pub const LOG_BAUD: u32 = 115_200;
