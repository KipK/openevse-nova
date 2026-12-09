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

/// UART RX bytes for the control task. Both ends run on core 1's executor, hence no lock.
/// 256 B is more than two seconds of controller replies at the link's poll rate; when the control
/// turn is stalled past that, the newest bytes are dropped and the link retries (checksum or
/// reply timeout), as for bytes lost on the wire.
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
async fn read_chunk(
    rx: &mut UartRx<'static, Async>,
    buf: &mut [u8],
) -> Result<usize, esp_hal::uart::RxError> {
    #[cfg(feature = "emu-poll-rx")]
    loop {
        let n = rx.read_buffered(buf)?;
        if n > 0 {
            return Ok(n);
        }
        embassy_futures::yield_now().await;
    }
    #[cfg(not(feature = "emu-poll-rx"))]
    rx.read_async(buf).await
}

/// Push `bytes` without waiting; returns how many did not fit. `try_write` stops at the end of the
/// ring buffer, so one call may take only part of `bytes` with room left (a byte was lost that way at
/// L2 before this loop).
fn push_all(pipe: &RxPipe, mut bytes: &[u8]) -> usize {
    while !bytes.is_empty() {
        match pipe.try_write(bytes) {
            Ok(n) => bytes = bytes.get(n..).unwrap_or(&[]),
            Err(_) => break,
        }
    }
    bytes.len()
}

/// `uart_rx` (core 1): UART RX -> `pipe`, never blocking on a slow control turn.
#[embassy_executor::task]
pub async fn uart_rx_task(mut rx: UartRx<'static, Async>, pipe: &'static RxPipe) -> ! {
    let mut chunk = [0u8; 32];
    // Raw bytes of the current wire line (including junk the link drops), for the log only.
    let mut raw: heapless::Vec<u8, RAW_LINE_CAP> = heapless::Vec::new();
    let mut dropped: u32 = 0;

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
                warn!("rapi: uart rx error: {:?}", e);
                continue;
            }
        };
        let bytes = chunk.get(..n).unwrap_or(&[]);

        let lost = push_all(pipe, bytes);
        if lost > 0 {
            dropped = dropped.wrapping_add(lost as u32);
            warn!("rapi: rx pipe full, {} bytes dropped so far", dropped);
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
