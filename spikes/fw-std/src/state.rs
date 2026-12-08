//! Tiny shared status flags and counters (no business logic, spike only).
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::Mutex;

pub static STA_UP: AtomicBool = AtomicBool::new(false);
pub static AP_UP: AtomicBool = AtomicBool::new(false);
pub static HTTP_UP: AtomicBool = AtomicBool::new(false);
pub static MQTT_UP: AtomicBool = AtomicBool::new(false);
pub static STA_IP: Mutex<String> = Mutex::new(String::new());
/// Number of times STA got an IP; re-associations = this minus one.
pub static STA_UPS: AtomicU32 = AtomicU32::new(0);

pub static RAPI_TX: AtomicU32 = AtomicU32::new(0);
/// Complete RX lines (CR-terminated) seen on the RAPI UART.
pub static RAPI_RX_LINES: AtomicU32 = AtomicU32::new(0);
pub static RAPI_TIMEOUTS: AtomicU32 = AtomicU32::new(0);
/// Last decoded `$GV` reply, `<firmware> <rapi>`; empty until one was decoded.
pub static RAPI_LAST_GV: Mutex<String> = Mutex::new(String::new());

/// Startup TLS probe figures (free heap in bytes). `None` = not run or failed.
#[derive(Clone, Default)]
pub struct TlsStats {
    /// `None` until the probe finished; then `Ok(())` or the failure reason.
    pub result: Option<Result<(), String>>,
    pub before: Option<u32>,
    pub min: Option<u32>,
    pub after: Option<u32>,
}
pub static TLS: Mutex<TlsStats> = Mutex::new(TlsStats {
    result: None,
    before: None,
    min: None,
    after: None,
});
