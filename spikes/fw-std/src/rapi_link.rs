//! UART1 RAPI round-trip: `$GV`, `$GS`, `$GG` (read commands only), using `crates/rapi`.
//! Every raw byte run is logged as `rapi: <ms> TX|RX <escaped bytes>` (same line in fw-nostd; tests/golden/log2rapi.py reads it).
use crate::{diag, state};
use esp_idf_svc::hal::cpu::{self, Core};
use esp_idf_svc::hal::delay::TickType;
use esp_idf_svc::hal::gpio::{AnyIOPin, Pins};
use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
use esp_idf_svc::hal::uart::{config::Config, UartDriver, UART1};
use esp_idf_svc::hal::units::Hertz;
use log::{info, warn};
use rapi::{
    correlate, decode, encode, typed, Command, Correlation, Inbound, LineReader, ReplyKind, SeqId,
};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const REPLY_TIMEOUT: Duration = Duration::from_millis(1500);
const CYCLE: Duration = Duration::from_secs(3);
const RAW_CAP: usize = 128;

/// ESP32 (openevse_wifi_v1): upstream RAPI wiring is GPIO1 TX / GPIO3 RX (RAPI_PORT=Serial);
/// the spike moves it onto the UART1 peripheral via the GPIO matrix.
/// ESP32-S3 (esp-emu L2): free pins 17/18; the emulator bridges UART1 regardless of pins.
#[cfg(esp32)]
fn rapi_pins(pins: Pins) -> (AnyIOPin<'static>, AnyIOPin<'static>) {
    (
        pins.gpio1.degrade_input_output(),
        pins.gpio3.degrade_input_output(),
    )
}
#[cfg(not(esp32))]
fn rapi_pins(pins: Pins) -> (AnyIOPin<'static>, AnyIOPin<'static>) {
    (
        pins.gpio17.degrade_input_output(),
        pins.gpio18.degrade_input_output(),
    )
}

fn escape(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() + 8);
    for &b in bytes {
        match b {
            b'\r' => s.push_str("\\r"),
            b'\n' => s.push_str("\\n"),
            b'\\' => s.push_str("\\\\"),
            0x20..=0x7e => s.push(b as char),
            _ => s.push_str(&format!("\\x{b:02x}")),
        }
    }
    s
}

fn log_raw(dir: &str, bytes: &[u8]) {
    info!(target: "rapi", "{} {} {}", diag::uptime_ms(), dir, escape(bytes));
}

pub fn spawn(uart1: UART1<'static>, pins: Pins) -> anyhow::Result<()> {
    let (tx, rx) = rapi_pins(pins);
    let uart = UartDriver::new(
        uart1,
        tx,
        rx,
        Option::<AnyIOPin>::None,
        Option::<AnyIOPin>::None,
        &Config::new().baudrate(Hertz(115_200)),
    )?;
    // D6 dual-core layout: the RAPI thread runs alone on core 1 (above the default priority);
    // every thread spawned afterwards (TLS probe, MQTT, OTA, diag) goes to core 0 with Wi-Fi.
    ThreadSpawnConfiguration {
        name: Some(c"rapi"),
        priority: 10,
        pin_to_core: Some(Core::Core1),
        ..Default::default()
    }
    .set()?;
    let spawned = std::thread::Builder::new()
        .name("rapi".into())
        .stack_size(6144)
        .spawn(move || run(uart));
    ThreadSpawnConfiguration {
        pin_to_core: Some(Core::Core0),
        ..Default::default()
    }
    .set()?;
    spawned?;
    Ok(())
}

fn note_max(max: &AtomicU32, value: Duration) {
    max.fetch_max(
        u32::try_from(value.as_millis()).unwrap_or(u32::MAX),
        Ordering::Relaxed,
    );
}

struct Pending {
    seq: SeqId,
    cmd: Command,
    sent: Instant,
}

fn run(uart: UartDriver<'static>) {
    let mut reader = LineReader::new();
    let mut seq = SeqId::FIRST;
    let cycle = [Command::GetVersion, Command::GetState, Command::GetMeter];
    let mut next_cmd = 0usize;
    let mut pending: Option<Pending> = None;
    let mut last_cycle = Instant::now() - CYCLE;
    let mut raw: heapless::Vec<u8, RAW_CAP> = heapless::Vec::new();
    let mut last_stack_log = Instant::now();
    let mut last_tx: Option<Instant> = None;
    info!("rapi: thread running on core {}", cpu::core() as u32);

    loop {
        // Read the core at runtime, every pass: proves where the thread really runs.
        state::RAPI_CORE.store(cpu::core() as u32, Ordering::Relaxed);
        // Send the next read command when idle.
        if pending.is_none() && last_cycle.elapsed() >= CYCLE {
            let cmd = cycle[next_cmd % cycle.len()].clone();
            next_cmd += 1;
            last_cycle = Instant::now();
            match encode(&cmd, seq) {
                Ok(frame) => {
                    log_raw("TX", frame.as_bytes());
                    if let Err(e) = uart.write(frame.as_bytes()) {
                        warn!("rapi: uart write failed: {e:?}");
                    } else {
                        state::RAPI_TX.fetch_add(1, Ordering::Relaxed);
                        let now = Instant::now();
                        if let Some(prev) = last_tx.replace(now) {
                            note_max(&state::RAPI_GAP_MAX_MS, now - prev);
                        }
                        pending = Some(Pending {
                            seq,
                            cmd,
                            sent: Instant::now(),
                        });
                        seq = seq.next();
                    }
                }
                Err(e) => warn!("rapi: encode {cmd:?}: {e:?}"),
            }
        }
        if let Some(p) = &pending {
            if p.sent.elapsed() >= REPLY_TIMEOUT {
                state::RAPI_TIMEOUTS.fetch_add(1, Ordering::Relaxed);
                warn!("rapi: timeout waiting for {:?} seq={}", p.cmd, p.seq.get());
                pending = None;
            }
        }

        let mut buf = [0u8; 32];
        let n = match uart.read(&mut buf, TickType::new_millis(50).ticks()) {
            Ok(n) => n,
            // esp-idf-hal reports "no byte within the timeout" as an error: not a failure.
            Err(e) if e.code() == esp_idf_svc::sys::ESP_ERR_TIMEOUT as i32 => 0,
            Err(e) => {
                warn!("rapi: uart read failed: {e:?}");
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        for &b in &buf[..n] {
            // Raw capture: flush a run at every line terminator (junk like the boot "0" included).
            if !(raw.is_empty() && b == b'\n') {
                if raw.push(b).is_err() {
                    log_raw("RX", &raw);
                    raw.clear();
                    let _ = raw.push(b);
                }
                if b == b'\r' || b == b'\n' {
                    log_raw("RX", &raw);
                    raw.clear();
                }
            }
            if let Some(line) = reader.push(b) {
                handle_line(line, &mut pending);
            }
        }
        if last_stack_log.elapsed() >= Duration::from_secs(30) {
            last_stack_log = Instant::now();
            diag::log_stack("rapi");
        }
    }
}

fn handle_line(line: &[u8], pending: &mut Option<Pending>) {
    state::RAPI_RX_LINES.fetch_add(1, Ordering::Relaxed);
    let inbound = match decode(line) {
        Ok(i) => i,
        Err(e) => {
            warn!("rapi: decode error {e:?}");
            return;
        }
    };
    match inbound {
        Inbound::Reply(reply) => {
            let Some(p) = pending.as_ref() else {
                warn!("rapi: unsolicited reply {reply:?}");
                return;
            };
            match correlate(p.seq, &reply) {
                Correlation::Matched => {
                    note_max(&state::RAPI_RTT_MAX_MS, p.sent.elapsed());
                    if reply.kind == ReplyKind::Ok {
                        report(&p.cmd, reply.data.as_str());
                    } else {
                        warn!("rapi: {:?} rejected ($NK)", p.cmd);
                    }
                    *pending = None;
                }
                Correlation::ControllerChecksumError => {
                    warn!("rapi: controller checksum error for {:?}", p.cmd);
                    *pending = None;
                }
                Correlation::Stale => warn!("rapi: stale reply discarded"),
            }
        }
        Inbound::Event(ev) => info!("rapi: event {ev:?}"),
        Inbound::Corrupt => warn!("rapi: corrupt frame (bad checksum)"),
        Inbound::Unchecked => warn!("rapi: frame without checksum"),
    }
}

fn report(cmd: &Command, data: &str) {
    match cmd {
        Command::GetVersion => {
            let v = typed::version(data);
            if let (Ok(v), Ok(mut last)) = (&v, state::RAPI_LAST_GV.lock()) {
                *last = format!("{} {}", v.firmware, v.rapi);
            }
            info!("rapi: version {v:?}");
        }
        Command::GetState => info!("rapi: status {:?}", typed::status(data)),
        Command::GetMeter => info!("rapi: meter {:?}", typed::meter(data)),
        other => info!("rapi: {other:?} -> {data}"),
    }
}
