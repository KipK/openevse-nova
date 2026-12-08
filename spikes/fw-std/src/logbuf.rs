//! Log tee: every `log::*` line goes to the ESP-IDF console (as before) and into a 16 KB RAM ring
//! served by `GET /log` (so the owner can read it when the console pin is out of reach).
//! ESP-IDF C-side logs (Wi-Fi driver etc.) do not pass through the `log` facade and are not mirrored.
use crate::diag;
#[path = "../../common/logring.rs"]
mod logring;
pub use logring::{LogRing, MAX_LINE};

use core::fmt::Write as _;
use esp_idf_svc::log::{EspIdfLogFilter, EspIdfLogger};
use log::{Log, Metadata, Record};
use std::sync::Mutex;

pub const RING_BYTES: usize = 16 * 1024;
static RING: Mutex<LogRing<RING_BYTES>> = Mutex::new(LogRing::new());
static CONSOLE: EspIdfLogger<EspIdfLogFilter> = EspIdfLogger::new(EspIdfLogFilter::new());
static TEE: Tee = Tee;

struct Tee;

impl Log for Tee {
    fn enabled(&self, m: &Metadata) -> bool {
        CONSOLE.enabled(m)
    }

    fn log(&self, r: &Record) {
        if !CONSOLE.enabled(r.metadata()) {
            return;
        }
        CONSOLE.log(r);
        // Same shape as fw-nostd's console line: `<ms> <LEVEL> <target>: <message>`.
        let mut line = heapless::String::<MAX_LINE>::new();
        // A too-long record is truncated, which is fine.
        let _ = write!(
            line,
            "{:>8} {:<5} {}: {}",
            diag::uptime_ms(),
            r.level(),
            r.target(),
            r.args()
        );
        if let Ok(mut ring) = RING.lock() {
            ring.push(&line);
        }
    }

    fn flush(&self) {}
}

/// Replaces `EspLogger::initialize_default()`.
pub fn init() {
    if log::set_logger(&TEE).is_ok() {
        log::set_max_level(CONSOLE.filter().get_max_level());
    }
}

/// `(first, last)` retained sequence numbers.
pub fn bounds() -> (u32, u32) {
    RING.lock()
        .map(|r| (r.first_seq(), r.last_seq()))
        .unwrap_or((0, 0))
}

/// Oldest line with seq > `after` (see `LogRing::next_after`). Holds the lock only for the copy.
pub fn next_after(after: u32, out: &mut [u8]) -> Option<(u32, usize)> {
    RING.lock().ok()?.next_after(after, out)
}
