//! `log` backend that never blocks the caller: records go into a bounded pipe and a task drains
//! it to a UART TX. On the classic ESP32 board the console cannot share the RAPI UART (the
//! controller is on it), so the log goes out on a separate TX pin (see `board`).
//! The emulator image (`emu-console-uart0`, classic ESP32 only) has no pipe and no drain task: it
//! writes each record straight to UART0 through `console::write_emu`.
//!
//! **The console ring** (`m1-debug-console` design D3, task 4.1): every image kind, the emulator
//! one included, also writes each record into one static `api::console::LogRing<4096>` inside the
//! critical section that already keeps a record whole. The ring takes the record without its
//! `\r\n` as one printable line (the ring writer escapes every byte outside 0x20..=0x7E), so the
//! line is `<ms> <LEVEL> <target>: <message>` as `tests/golden/log2rapi.py` reads it. The ring has a
//! target filter ([`ring_takes`]) that the UART drain and the emulator output do not: records of
//! Nova's own crates at the configured level, any other crate only at `Warn` and above, so the
//! radio and network stacks' `Info` chatter does not push the `rapi:` lines out of 4 KiB. Readers:
//! [`with_ring`] (the stream session's console source, task 4.2) and `GET /debug/log` on test
//! images (`hooks.rs`).

use core::cell::RefCell;
use core::fmt::Write as _;

use api::console::Ring;
use critical_section::Mutex;
use log::{Level, LevelFilter, Log, Metadata, Record};

/// Longest formatted record in bytes; longer ones are cut.
const MAX_LINE: usize = 320;

static LOGGER: PipeLogger = PipeLogger;

/// What the UART drain has not sent yet (115,200 baud carries 11.5 B/ms). A boot logs about 4 KiB
/// in its first 150 ms (L2), the storage lines and then the RAPI handshake. The classic chip has no
/// RAM for that since `m4-rfid` (design D7): 2 KiB there, so the UART copy of a boot loses part of
/// the handshake lines, which the console ring keeps. The esp32s3 has the RAM and keeps 4 KiB.
#[cfg(not(feature = "emu-console-uart0"))]
const LOG_PIPE_BYTES: usize = if cfg!(feature = "esp32") { 2048 } else { 4096 };

#[cfg(not(feature = "emu-console-uart0"))]
static LOG_PIPE: embassy_sync::pipe::Pipe<
    crate::raw_lock::CriticalSectionRawMutex,
    LOG_PIPE_BYTES,
> = embassy_sync::pipe::Pipe::new();

/// The console ring. Statics are zero-initialised, so it lives in `.bss` (4 KiB plus a few words).
static RING: Mutex<RefCell<Ring>> = Mutex::new(RefCell::new(Ring::new()));

/// Roots of the module paths (and explicit targets) that are Nova's own: the firmware crate
/// (`nova_esp32::...`), the host crates it links, and the `rapi` and `console` targets of the raw
/// frame lines and the console's own lines.
const NOVA_TARGETS: [&str; 7] = [
    "nova_esp32",
    "rapi",
    "evse_core",
    "api",
    "config",
    "nvs_map",
    "console",
];

/// Whether the ring takes a record (design D3): Nova's targets at the configured level (the caller
/// has applied `log::max_level()` already), any other crate at `Warn` and above. A target belongs
/// to Nova when its first path segment is one of [`NOVA_TARGETS`] (`rapi`, `rapi::link`,
/// `nova_esp32::wifi`), never when it merely starts with one (`rapi_x`, `api_gateway`).
fn ring_takes(target: &str, level: Level) -> bool {
    let root = target.split("::").next().unwrap_or(target);
    level <= Level::Warn || NOVA_TARGETS.contains(&root)
}

/// Runs `f` on the console ring inside one critical section. `f` must be short (a few microseconds:
/// the reader copies at most 256 B) and must not log, since the logger takes the same section to
/// write the ring (a record logged from `f` would find the ring borrowed and skip its ring line).
pub fn with_ring<R>(f: impl FnOnce(&Ring) -> R) -> R {
    critical_section::with(|cs| f(&RING.borrow_ref(cs)))
}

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
        // A too-long record is truncated, which is fine for a console. The `\r\n` goes on after the
        // ring has taken the line (the ring adds its own `\n`).
        let _ = write!(
            line,
            "{:>8} {:<5} {}: {}",
            ms,
            record.level(),
            record.target(),
            record.args()
        );
        let ring_line = ring_takes(record.target(), record.level()).then(|| line.len());
        let _ = line.push_str("\r\n"); // may be cut when the record filled the buffer
        #[cfg(feature = "emu-console-uart0")]
        crate::console::write_emu(line.as_bytes());
        // One critical section for the record (esp-hal's critical section nests): the ring line and
        // the pipe bytes stay whole against the other core's records. Full pipe: drop the tail rather
        // than block (a record is never worth a stall). `try_write` stops at the end of the ring
        // buffer, so it is repeated for the rest (records were cut in two at the wrap before, L2).
        // The ring is written with `try_borrow_mut`: a logger never panics, and the ring is only
        // borrowed here and in `with_ring`, whose closure must not log.
        critical_section::with(|cs| {
            if let Some(len) = ring_line
                && let Ok(mut ring) = RING.borrow(cs).try_borrow_mut()
            {
                ring.write_line(line.as_bytes().get(..len).unwrap_or_default());
            }
            #[cfg(not(feature = "emu-console-uart0"))]
            {
                let mut rest = line.as_bytes();
                while let Some(n) = LOG_PIPE.try_write(rest).ok().filter(|n| *n > 0) {
                    rest = rest.get(n..).unwrap_or(&[]);
                }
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
