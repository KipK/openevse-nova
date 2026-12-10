//! `log` backend that never blocks the caller: records go into a bounded pipe and a task drains
//! it to a UART TX. On the classic ESP32 board the console cannot share the RAPI UART (the
//! controller is on it), so the log goes out on a separate TX pin (see `board`).
//! The emulator image (`emu-console-uart0`, classic ESP32 only) has no pipe and no drain task: it
//! writes each record straight to UART0 through `console::write_emu`.
//! The in-RAM log ring is `m1-debug-console` task 4.1 (not built yet); its `test-hooks` route
//! `/debug/log` (task 5.2, `hooks.rs`) answers 501 until it is.

use core::fmt::Write as _;

use log::{LevelFilter, Log, Metadata, Record};

/// Longest formatted record in bytes; longer ones are cut.
const MAX_LINE: usize = 320;

static LOGGER: PipeLogger = PipeLogger;

#[cfg(not(feature = "emu-console-uart0"))]
static LOG_PIPE: embassy_sync::pipe::Pipe<
    embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex,
    4096,
> = embassy_sync::pipe::Pipe::new();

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
        let _ = line.push_str("\r\n"); // may be cut when the record filled the buffer
        #[cfg(feature = "emu-console-uart0")]
        crate::console::write_emu(line.as_bytes());
        // Full pipe: drop the tail rather than block (a record is never worth a stall). `try_write`
        // stops at the end of the ring buffer, so it is repeated for the rest (records were cut in two
        // at the wrap before, L2); one critical section around the loop keeps the record whole
        // against the other core's records (esp-hal's critical section nests).
        #[cfg(not(feature = "emu-console-uart0"))]
        critical_section::with(|_| {
            let mut rest = line.as_bytes();
            while let Some(n) = LOG_PIPE.try_write(rest).ok().filter(|n| *n > 0) {
                rest = rest.get(n..).unwrap_or(&[]);
            }
        });
    }

    fn flush(&self) {}
}

pub fn init(level: LevelFilter) {
    // set_logger only fails if called twice.
    let _ = log::set_logger(&LOGGER);
    log::set_max_level(level);
}

#[cfg(not(feature = "emu-console-uart0"))]
#[embassy_executor::task]
pub async fn drain_task(mut tx: esp_hal::uart::UartTx<'static, esp_hal::Async>) {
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
