//! RAPI link on UART1, core 1: read-only `$GV` / `$GS` / `$GG` polling using `crates/rapi`.
//!
//! Skeleton of task 1.1: the `Charger`-driven control turn replaces `poll_task` in group 3
//! (design D4). Rules kept from the `rapi-protocol` skill: only read commands are built here,
//! one outstanding command, sequence ids 01..FF, CR-only framing through `LineReader`. Every raw
//! TX frame and RX line is logged for the L2 smoke and golden captures as
//! `rapi: <ms> TX|RX <escaped bytes>` (tests/golden/log2rapi.py reads it).

use core::fmt::Write as _;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::{Duration, Instant, with_timeout};
use esp_hal::{
    Async,
    uart::{UartRx, UartTx},
};
use log::{info, warn};
use rapi::{Command, Inbound, LineReader, ReplyKind, SeqId, decode, encode, typed};

static INBOUND: Channel<CriticalSectionRawMutex, Inbound, 4> = Channel::new();

/// Core the RAPI task last ran on (read at runtime by the task itself); `u32::MAX` = not started.
static CORE: AtomicU32 = AtomicU32::new(u32::MAX);

/// Set by core 1 once the RAPI UART owns its pins. On the classic ESP32 GPIO1 (the controller's RX)
/// keeps its IO_MUX default, U0TXD, until `with_tx`, so core 0 waits for this flag before it starts
/// the radio: a ROM `ets_printf` from the radio blobs must never reach the controller (design D9).
pub static UART_READY: AtomicBool = AtomicBool::new(false);

fn note_core() {
    CORE.store(esp_hal::system::Cpu::current() as u32, Ordering::Relaxed);
}

const REPLY_TIMEOUT: Duration = Duration::from_millis(1500);

// Emulator image only. Under esp-emu 1.5.0 on the classic ESP32 Embassy time advances (~200 RX polls
// per ms) but the timer alarm never wakes a task that is only waiting on it, so a reply lost before
// the first RX byte (the first frame sent before the relay was attached to the UART1 TCP bridge, CI
// run 48231011018) never timed out and the link waited forever. These waits therefore re-check
// `Instant::now()` on every executor turn, like `read_chunk` polls the RX FIFO. Never compiled into
// the release or test images, which keep the alarm-driven `with_timeout` / `Timer`.

/// Wait for `d`.
#[cfg(feature = "emu-poll-rx")]
async fn pause_polled(d: Duration) {
    let end = Instant::now() + d;
    while Instant::now() < end {
        embassy_futures::yield_now().await;
    }
}

/// Next inbound item, or `None` once `remaining` has passed.
#[cfg(feature = "emu-poll-rx")]
async fn receive_polled(remaining: Duration) -> Option<Inbound> {
    let end = Instant::now() + remaining;
    loop {
        if let Ok(item) = INBOUND.try_receive() {
            return Some(item);
        }
        if Instant::now() >= end {
            return None;
        }
        embassy_futures::yield_now().await;
    }
}

const RAW_LINE_CAP: usize = 96;

/// Log one raw chunk as `rapi: <ms> <dir> <escaped>`: `\r` `\n` `\\`, other non-printable as `\xhh`
/// (the escaping of the golden files).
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

    let deadline = Instant::now() + REPLY_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        #[cfg(feature = "emu-poll-rx")]
        let next = receive_polled(remaining).await;
        #[cfg(not(feature = "emu-poll-rx"))]
        let next = with_timeout(remaining, INBOUND.receive()).await.ok();
        match next {
            Some(Inbound::Reply(reply)) => match rapi::correlate(seq, &reply) {
                rapi::Correlation::Matched => return Some(reply),
                rapi::Correlation::Stale => warn!("rapi: stale reply ignored"),
                rapi::Correlation::ControllerChecksumError => {
                    warn!("rapi: controller reported a checksum error");
                    return None;
                }
            },
            Some(Inbound::Event(event)) => info!("rapi: async event {:?}", event),
            Some(other) => warn!("rapi: ignoring {:?}", other),
            None => {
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
    #[cfg(feature = "emu-poll-rx")]
    let mut gv_answered = false;
    loop {
        note_core();
        // $GV first, then again every 30 cycles; $GS every cycle; $GG every 3rd. The emulator image
        // also repeats a $GV that got no reply, so a frame lost at start-up is not left for 60 s.
        #[cfg(feature = "emu-poll-rx")]
        let gv_due = cycle.is_multiple_of(30) || !gv_answered;
        #[cfg(not(feature = "emu-poll-rx"))]
        let gv_due = cycle.is_multiple_of(30);
        if gv_due {
            if let Some(reply) = transact(&mut tx, &Command::GetVersion, seq).await {
                #[cfg(feature = "emu-poll-rx")]
                {
                    gv_answered = true;
                }
                match (reply.kind, typed::version(&reply.data)) {
                    (ReplyKind::Ok, Ok(v)) => info!("rapi: GV {:?}", v),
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
        #[cfg(feature = "emu-poll-rx")]
        pause_polled(Duration::from_secs(2)).await;
        #[cfg(not(feature = "emu-poll-rx"))]
        embassy_time::Timer::after(Duration::from_secs(2)).await;
    }
}
