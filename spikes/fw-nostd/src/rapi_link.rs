//! RAPI link on UART1: read-only `$GV` / `$GS` / `$GG` polling using `crates/rapi`.
//!
//! Rules kept from the `rapi-protocol` skill: only read commands are ever built (the spike has
//! no set command), one outstanding command, sequence ids 01..FF, CR-only framing through
//! `LineReader`. Every raw TX frame and RX line is logged for L3 golden captures, in the
//! golden-file shape `<ms> <dir> <escaped bytes>` (the log prefix carries the level and tag).

use core::fmt::Write as _;

use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use esp_hal::{
    Async,
    uart::{UartRx, UartTx},
};
use log::{info, warn};
use rapi::{Command, Inbound, LineReader, ReplyKind, SeqId, decode, encode, typed};

static INBOUND: Channel<CriticalSectionRawMutex, Inbound, 4> = Channel::new();

const REPLY_TIMEOUT: Duration = Duration::from_millis(1500);
const RAW_LINE_CAP: usize = 96;

/// Log one raw chunk as `RAPI <ms> <dir> <escaped>` (CR as `\r`, LF as `\n`, others as `\xNN`).
fn log_raw(dir: &str, bytes: &[u8]) {
    let mut s = heapless::String::<256>::new();
    for &b in bytes {
        let _ = match b {
            b'\r' => s.write_str("\\r"),
            b'\n' => s.write_str("\\n"),
            0x20..=0x7E if b != b'\\' => s.write_char(b as char),
            _ => write!(s, "\\x{:02X}", b),
        };
    }
    info!("RAPI {} {} {}", Instant::now().as_millis(), dir, s);
}

#[embassy_executor::task]
pub async fn rx_task(mut rx: UartRx<'static, Async>) -> ! {
    let mut reader = LineReader::new();
    let mut chunk = [0u8; 32];
    // Raw bytes of the current wire line (including junk the LineReader drops).
    let mut raw: heapless::Vec<u8, RAW_LINE_CAP> = heapless::Vec::new();

    loop {
        // Idle flush so a partial line (boot junk without CR) is still captured.
        let read = if raw.is_empty() {
            Some(rx.read_async(&mut chunk).await)
        } else {
            with_timeout(Duration::from_millis(250), rx.read_async(&mut chunk))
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
        match with_timeout(remaining, INBOUND.receive()).await {
            Ok(Inbound::Reply(reply)) => match rapi::correlate(seq, &reply) {
                rapi::Correlation::Matched => return Some(reply),
                rapi::Correlation::Stale => warn!("rapi: stale reply ignored"),
                rapi::Correlation::ControllerChecksumError => {
                    warn!("rapi: controller reported a checksum error");
                    return None;
                }
            },
            Ok(Inbound::Event(event)) => info!("rapi: async event {:?}", event),
            Ok(other) => warn!("rapi: ignoring {:?}", other),
            Err(_) => {
                warn!("rapi: timeout waiting for reply to {:?}", command);
                return None;
            }
        }
    }
}

#[embassy_executor::task]
pub async fn poll_task(mut tx: UartTx<'static, Async>) -> ! {
    let mut seq = SeqId::FIRST;
    let mut cycle = 0u32;
    loop {
        // $GV first, then again every 30 cycles; $GS every cycle; $GG every 3rd.
        if cycle.is_multiple_of(30) {
            if let Some(reply) = transact(&mut tx, &Command::GetVersion, seq).await {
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
        Timer::after(Duration::from_secs(2)).await;
    }
}
