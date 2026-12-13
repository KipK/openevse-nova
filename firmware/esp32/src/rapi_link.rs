//! RAPI UART on core 1 (design D2, D4): the `uart_rx` task moves received bytes into a same-core
//! pipe for the `control` task, which owns the `Charger` and writes its frames. Framing, sequence ids,
//! retries and the command choice are all the `Charger`'s (crates/rapi `link`); this module only
//! moves bytes. Every raw TX frame and RX line is logged for the L2 checks and golden captures as
//! `rapi: <ms> TX|RX <escaped bytes>` (tests/golden/log2rapi.py reads it).

use core::fmt::Write as _;
use core::sync::atomic::AtomicBool;

use embassy_sync::{blocking_mutex::raw::NoopRawMutex, pipe::Pipe};
use embassy_time::{Duration, Instant, with_timeout};
use esp_hal::{
    Async,
    uart::{UartRx, UartTx},
};
use log::{info, warn};
use rapi::RxGate;

/// UART RX bytes for the control task. Both ends run on core 1's executor, hence no lock.
/// 256 B is more than two seconds of controller replies at the link's poll rate; when the control
/// turn is stalled past that, the newest bytes are dropped and the link retries (reply timeout),
/// as for bytes lost on the wire. An `RxGate` closes the line a loss cut, so its head is never
/// joined to the tail of a later line.
pub type RxPipe = Pipe<NoopRawMutex, 256>;

/// Set by core 1 once the RAPI UART owns its pins. On the classic ESP32 GPIO1 (the controller's RX)
/// keeps its IO_MUX default, U0TXD, until `with_tx`, so core 0 waits for this flag before it starts
/// the radio: a ROM `ets_printf` from the radio blobs must never reach the controller (design D9).
pub static UART_READY: AtomicBool = AtomicBool::new(false);

const RAW_LINE_CAP: usize = 96;

/// Log one raw chunk as `rapi: <ms> <dir> <escaped>`: `\r` `\n` `\\`, other non-printable as `\xhh`
/// (the escaping of the golden files).
pub fn log_raw(dir: &str, bytes: &[u8]) {
    let mut s = heapless::String::<256>::new();
    for &b in bytes {
        let _ = match b {
            b'\r' => s.write_str("\\r"),
            b'\n' => s.write_str("\\n"),
            b'\\' => s.write_str("\\\\"),
            0x20..=0x7E => s.write_char(b as char),
            _ => write!(s, "\\x{:02x}", b),
        };
    }
    info!(target: "rapi", "{} {} {}", Instant::now().as_millis(), dir, s);
}

/// Read at least one byte. With `emu-poll-rx` the FIFO is polled (esp-emu's classic ESP32 does not
/// raise UART interrupts to the async driver; emulator image only); otherwise the
/// interrupt-driven `read_async`.
///
/// Every RX FIFO read runs inside the global critical section: `read_buffered` directly, and each
/// poll of `read_async` (only a poll reads the FIFO; nothing is held between polls). A FIFO read
/// stopped midway hangs every APB access of both CPUs (ESP32 errata CPU-3.21), and esp-hal's
/// interrupt mask does not stop an RTC_CNTL stall. Core 1 is no longer stalled while it runs
/// (`flash.rs`, `hold.rs`, design D7) except by the `rtc` bench diagnostic of test images, which
/// stalls it only inside core 0's critical section; this keeps that diagnostic free of the
/// FIFO case.
async fn read_chunk(
    rx: &mut UartRx<'static, Async>,
    buf: &mut [u8],
) -> Result<usize, esp_hal::uart::RxError> {
    #[cfg(feature = "emu-poll-rx")]
    loop {
        let n = critical_section::with(|_| rx.read_buffered(&mut *buf))?;
        if n > 0 {
            return Ok(n);
        }
        crate::cores::emu_poll_yield().await;
    }
    #[cfg(not(feature = "emu-poll-rx"))]
    {
        let mut read = core::pin::pin!(rx.read_async(buf));
        core::future::poll_fn(|cx| critical_section::with(|_| read.as_mut().poll(cx))).await
    }
}

/// Push what fits without waiting; returns how many bytes were taken. `try_write` stops at the end
/// of the ring buffer, so one call may take only part of `bytes` with room left (a byte was lost
/// that way at L2 before this loop).
fn push_some(pipe: &RxPipe, mut bytes: &[u8]) -> usize {
    let mut taken = 0;
    while !bytes.is_empty() {
        match pipe.try_write(bytes) {
            Ok(n) => {
                taken += n;
                bytes = bytes.get(n..).unwrap_or(&[]);
            }
            Err(_) => break,
        }
    }
    taken
}

/// `uart_rx` (core 1): UART RX -> `pipe`, never blocking on a slow control turn.
#[embassy_executor::task]
pub async fn uart_rx_task(mut rx: UartRx<'static, Async>, pipe: &'static RxPipe) -> ! {
    let mut chunk = [0u8; 32];
    // Raw bytes of the current wire line (including junk the link drops), for the log only.
    let mut raw: heapless::Vec<u8, RAW_LINE_CAP> = heapless::Vec::new();
    // A loss (pipe full, UART error) closes the line it cut: see `rapi::RxGate`.
    let mut gate = RxGate::new();

    loop {
        // Idle flush so a partial line (boot junk without CR) is still logged. (On the emulator
        // image the polled read wakes itself, so the timeout is checked on every poll.)
        let read = if raw.is_empty() {
            Some(read_chunk(&mut rx, &mut chunk).await)
        } else {
            with_timeout(Duration::from_millis(250), read_chunk(&mut rx, &mut chunk))
                .await
                .ok()
        };
        let Some(read) = read else {
            log_raw("RX", &raw);
            raw.clear();
            continue;
        };
        let n = match read {
            Ok(n) => n,
            Err(e) => {
                if gate.cut() {
                    warn!("rapi: uart rx error {:?}, dropping to the next line end", e);
                }
                continue;
            }
        };
        let bytes = chunk.get(..n).unwrap_or(&[]);

        // Logged once per stall: its first loss, then its end.
        let report = gate.forward(bytes, |b| push_some(pipe, b));
        if report.stall_started {
            warn!("rapi: rx pipe full, dropping to the next line end");
        }
        if let Some(dropped) = report.recovered_after {
            warn!("rapi: rx resynced, {} bytes dropped", dropped);
        }

        for &byte in bytes {
            if raw.push(byte).is_err() {
                log_raw("RX", &raw);
                raw.clear();
                let _ = raw.push(byte);
            }
            if byte == b'\r' || byte == b'\n' {
                if !(byte == b'\n' && raw.len() == 1) {
                    log_raw("RX", &raw);
                }
                raw.clear();
            }
        }
    }
}

/// Write one whole frame. An error is logged and the rest of the frame dropped: the controller
/// sees a bad or missing frame and the link's reply timeout retries it.
pub async fn write_frame(tx: &mut UartTx<'static, Async>, frame: &[u8]) {
    log_raw("TX", frame);
    let mut sent = 0;
    while let Some(rest) = frame.get(sent..).filter(|r| !r.is_empty()) {
        match tx.write_async(rest).await {
            Ok(0) => return,
            Ok(n) => sent += n,
            Err(e) => {
                warn!("rapi: uart tx error: {:?}", e);
                return;
            }
        }
    }
}
