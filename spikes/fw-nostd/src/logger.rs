//! `log` backend that never blocks the caller: records go into a bounded pipe and a task drains
//! it to a UART TX. On the classic ESP32 board the console cannot share the RAPI UART (the
//! controller is on it), so the log goes out on a separate TX pin (see `board`).

use core::cell::RefCell;
use core::fmt::Write as _;

use embassy_sync::{
    blocking_mutex::{Mutex, raw::CriticalSectionRawMutex},
    pipe::Pipe,
};
use esp_hal::{Async, uart::UartTx};
use log::{LevelFilter, Log, Metadata, Record};

#[path = "../../common/logring.rs"]
mod logring;
pub use logring::MAX_LINE;

/// `GET /log` source: the last ~16 KB of log lines, fed from `PipeLogger::log`.
static RING: Mutex<CriticalSectionRawMutex, RefCell<logring::LogRing<{ 16 * 1024 }>>> =
    Mutex::new(RefCell::new(logring::LogRing::new()));

/// `(first, last)` retained sequence numbers.
pub fn bounds() -> (u32, u32) {
    RING.lock(|r| {
        let r = r.borrow();
        (r.first_seq(), r.last_seq())
    })
}

/// Oldest line with seq > `after` copied into `out`: `(seq, len)`. The lock covers one copy only.
pub fn next_after(after: u32, out: &mut [u8]) -> Option<(u32, usize)> {
    RING.lock(|r| r.borrow().next_after(after, out))
}

static LOG_PIPE: Pipe<CriticalSectionRawMutex, 4096> = Pipe::new();
static LOGGER: PipeLogger = PipeLogger;

struct PipeLogger;

impl Log for PipeLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        // One formatted record, one pipe write: records from different tasks do not interleave.
        let mut line = heapless::String::<{ MAX_LINE + 2 }>::new();
        let ms = embassy_time::Instant::now().as_millis();
        // A too-long record is truncated, which is fine for a console.
        let _ = write!(
            line,
            "{:>8} {:<5} {}: {}",
            ms,
            record.level(),
            record.target(),
            record.args()
        );
        // picoserve logs three INFO lines per request: polling /log would fill the ring with them.
        if !(record.target() == "picoserve" && record.level() >= log::Level::Info) {
            RING.lock(|r| r.borrow_mut().push(&line));
        }
        // emu-console-uart0: blocking polled console (esp-println); esp-emu never completes the async UART0 TX on the classic chip.
        #[cfg(all(feature = "esp32", feature = "emu-console-uart0"))]
        esp_println::println!("{}", line);
        let _ = line.push_str("\r\n"); // may be cut when the record filled the buffer
        // Full pipe: drop the tail rather than block (a record is never worth a stall).
        let _ = LOG_PIPE.try_write(line.as_bytes());
    }

    fn flush(&self) {}
}

pub fn init(level: LevelFilter) {
    // set_logger only fails if called twice.
    let _ = log::set_logger(&LOGGER);
    log::set_max_level(level);
}

#[embassy_executor::task]
pub async fn drain_task(mut tx: UartTx<'static, Async>) {
    let mut buf = [0u8; 128];
    loop {
        let n = LOG_PIPE.read(&mut buf).await;
        let mut sent = 0;
        while sent < n {
            match tx.write_async(&buf[sent..n]).await {
                Ok(0) | Err(_) => break,
                Ok(m) => sent += m,
            }
        }
    }
}
