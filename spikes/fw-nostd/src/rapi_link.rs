//! RAPI link on UART1: read-only `$GV` / `$GS` / `$GG` polling using `crates/rapi`.
//!
//! Rules kept from the `rapi-protocol` skill: only read commands are ever built (the spike has
//! no set command), one outstanding command, sequence ids 01..FF, CR-only framing through
//! `LineReader`. Every raw TX frame and RX line is logged for L3 golden captures as
//! `rapi: <ms> TX|RX <escaped bytes>`, the same line fw-std logs (tests/golden/log2rapi.py reads it).

use core::cell::RefCell;
use core::fmt::Write as _;
use core::sync::atomic::{AtomicU32, Ordering};

use embassy_sync::{
    blocking_mutex::{Mutex, raw::CriticalSectionRawMutex},
    channel::Channel,
};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use esp_hal::{
    Async,
    uart::{UartRx, UartTx},
};
use log::{info, warn};
use rapi::{Command, Inbound, LineReader, ReplyKind, SeqId, decode, encode, typed};

static INBOUND: Channel<CriticalSectionRawMutex, Inbound, 4> = Channel::new();

/// Counters and last `$GV` for `/status`.
pub static TX: AtomicU32 = AtomicU32::new(0);
/// Complete RX lines (CR-terminated).
pub static RX_LINES: AtomicU32 = AtomicU32::new(0);
pub static TIMEOUTS: AtomicU32 = AtomicU32::new(0);
/// Core the RAPI task last ran on (read at runtime by the task itself); `u32::MAX` = not started.
pub static CORE: AtomicU32 = AtomicU32::new(u32::MAX);
/// Worst reply round-trip (TX to matched reply) since boot, ms.
pub static RTT_MAX_MS: AtomicU32 = AtomicU32::new(0);
/// Worst gap between two consecutive TX frames since boot, ms (nominal value = the poll cycle).
pub static GAP_MAX_MS: AtomicU32 = AtomicU32::new(0);
static LAST_TX_MS: AtomicU32 = AtomicU32::new(u32::MAX);

fn now_ms() -> u32 {
    // Wraps after 49 days; the max trackers use wrapping_sub so a wrap does not produce a spike.
    Instant::now().as_millis() as u32
}

fn note_core() {
    CORE.store(esp_hal::system::Cpu::current() as u32, Ordering::Relaxed);
}
static LAST_GV: Mutex<CriticalSectionRawMutex, RefCell<heapless::String<48>>> =
    Mutex::new(RefCell::new(heapless::String::new()));

/// Last decoded `$GV` reply as `<firmware> <rapi>`, empty until one was decoded.
pub fn last_gv() -> heapless::String<48> {
    LAST_GV.lock(|g| g.borrow().clone())
}

const REPLY_TIMEOUT: Duration = Duration::from_millis(1500);
const RAW_LINE_CAP: usize = 96;

/// Log one raw chunk as `rapi: <ms> <dir> <escaped>`: `\r` `\n` `\\`, other non-printable as `\xhh`
/// (the exact escaping of fw-std and of the golden files).
fn log_raw(dir: &str, bytes: &[u8]) {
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
/// raise UART interrupts to the async driver); otherwise the interrupt-driven `read_async`.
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

#[embassy_executor::task]
pub async fn rx_task(mut rx: UartRx<'static, Async>) -> ! {
    note_core();
    let mut reader = LineReader::new();
    let mut chunk = [0u8; 32];
    // Raw bytes of the current wire line (including junk the LineReader drops).
    let mut raw: heapless::Vec<u8, RAW_LINE_CAP> = heapless::Vec::new();

    loop {
        // Idle flush so a partial line (boot junk without CR) is still captured.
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

        for &byte in &chunk[..n] {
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
            if let Some(line) = reader.push(byte) {
                RX_LINES.fetch_add(1, Ordering::Relaxed);
                match decode(line) {
                    Ok(inbound) => {
                        // Never block the UART reader on a slow consumer: drop if full.
                        let _ = INBOUND.try_send(inbound);
                    }
                    Err(e) => warn!("rapi: decode error: {:?}", e),
                }
            }
        }
    }
}

async fn transact(
    tx: &mut UartTx<'static, Async>,
    command: &Command,
    seq: SeqId,
) -> Option<rapi::Reply> {
    let frame = match encode(command, seq) {
        Ok(f) => f,
        Err(e) => {
            warn!("rapi: encode failed: {:?}", e);
            return None;
        }
    };
    log_raw("TX", frame.as_bytes());
    // Drop replies that belong to an older command before sending a new one.
    while INBOUND.try_receive().is_ok() {}
    let mut sent = 0;
    while sent < frame.as_bytes().len() {
        match tx.write_async(&frame.as_bytes()[sent..]).await {
            Ok(n) => sent += n,
            Err(e) => {
                warn!("rapi: uart tx error: {:?}", e);
                return None;
            }
        }
    }

    TX.fetch_add(1, Ordering::Relaxed);
    let sent_ms = now_ms();
    let prev_tx = LAST_TX_MS.swap(sent_ms, Ordering::Relaxed);
    if prev_tx != u32::MAX {
        GAP_MAX_MS.fetch_max(sent_ms.wrapping_sub(prev_tx), Ordering::Relaxed);
    }
    let deadline = Instant::now() + REPLY_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match with_timeout(remaining, INBOUND.receive()).await {
            Ok(Inbound::Reply(reply)) => match rapi::correlate(seq, &reply) {
                rapi::Correlation::Matched => {
                    RTT_MAX_MS.fetch_max(now_ms().wrapping_sub(sent_ms), Ordering::Relaxed);
                    return Some(reply);
                }
                rapi::Correlation::Stale => warn!("rapi: stale reply ignored"),
                rapi::Correlation::ControllerChecksumError => {
                    warn!("rapi: controller reported a checksum error");
                    return None;
                }
            },
            Ok(Inbound::Event(event)) => info!("rapi: async event {:?}", event),
            Ok(other) => warn!("rapi: ignoring {:?}", other),
            Err(_) => {
                TIMEOUTS.fetch_add(1, Ordering::Relaxed);
                warn!("rapi: timeout waiting for reply to {:?}", command);
                return None;
            }
        }
    }
}

#[embassy_executor::task]
pub async fn poll_task(mut tx: UartTx<'static, Async>) -> ! {
    note_core();
    info!(
        "rapi: tasks running on core {}",
        CORE.load(Ordering::Relaxed)
    );
    let mut seq = SeqId::FIRST;
    let mut cycle = 0u32;
    loop {
        note_core();
        // $GV first, then again every 30 cycles; $GS every cycle; $GG every 3rd.
        if cycle.is_multiple_of(30) {
            if let Some(reply) = transact(&mut tx, &Command::GetVersion, seq).await {
                match (reply.kind, typed::version(&reply.data)) {
                    (ReplyKind::Ok, Ok(v)) => {
                        LAST_GV.lock(|g| {
                            let mut g = g.borrow_mut();
                            g.clear();
                            let _ = write!(g, "{} {}", v.firmware, v.rapi);
                        });
                        info!("rapi: GV {:?}", v)
                    }
                    other => warn!("rapi: GV reply {:?}", other),
                }
            }
            seq = seq.next();
        }
        if let Some(reply) = transact(&mut tx, &Command::GetState, seq).await {
            match (reply.kind, typed::status(&reply.data)) {
                (ReplyKind::Ok, Ok(s)) => info!("rapi: GS {:?}", s),
                other => warn!("rapi: GS reply {:?}", other),
            }
        }
        seq = seq.next();
        if cycle.is_multiple_of(3) {
            if let Some(reply) = transact(&mut tx, &Command::GetMeter, seq).await {
                match (reply.kind, typed::meter(&reply.data)) {
                    (ReplyKind::Ok, Ok(m)) => info!("rapi: GG {:?}", m),
                    other => warn!("rapi: GG reply {:?}", other),
                }
            }
            seq = seq.next();
        }
        cycle = cycle.wrapping_add(1);
        Timer::after(Duration::from_secs(2)).await;
    }
}
