//! L2 host harness for the sans-IO link (task 6.4): runs `rapi::link::Link` on the PC
//! against `nova-rapi-relay --strict` and the OpenEVSE_Emulator, without the ESP32.
//!
//! The example listens on TCP for the relay's ESP side, drives the link with a wall clock
//! and a scripted core (target refreshed at 1 Hz and right after every `Synced`), and
//! plays a fixed script: resync, plug (simulator HTTP API), target 16 A → 10 A, pause,
//! run 10 A marked wake (change `m1-charge-control`, design D4: the only way the link
//! sends `$FE`; the core goes back to a plain run target once `$FE` is sent), `$AB`
//! injected through the relay control port, then `cut 10`. Every frame and event is
//! printed with its time; the checks at the end decide the exit code.
//!
//! ```sh
//! cargo run -p rapi --example link_host -- [--listen 127.0.0.1:5556] \
//!     [--control 127.0.0.1:5558] [--sim-http 127.0.0.1:8080] [--augment]
//! ```
//!
//! Without `--augment` the simulator is not a real controller: no `$GY` and no `$SB`, so the
//! heartbeat stays unavailable (no pulse, no `$SB`) and the resolver would keep charging
//! paused (fail closed, owner decision Q1). The scripted core here sends run targets
//! anyway, to exercise the current path. With `--augment` (relay `--augment`) the relay
//! emulates the heartbeat, `$SV`, `$SB` and `$FF`; the checks then assert them, and the
//! `$AB` is injected with the relay's `reboot` command so the emulated state is reset too.
use std::error::Error;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use rapi::link::{Health, Link, LinkConfig, LinkEvent, Start, Target, TargetKind};

type Res<T> = Result<T, Box<dyn Error>>;

struct Args {
    listen: String,
    control: String,
    sim_http: String,
    /// The relay runs with `--augment`: heartbeat, `$SV`, `$SB` and `$FF` are emulated.
    augment: bool,
}

fn args() -> Res<Args> {
    let mut a = Args {
        listen: "127.0.0.1:5556".into(),
        control: "127.0.0.1:5558".into(),
        sim_http: "127.0.0.1:8080".into(),
        augment: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        if flag == "--augment" {
            a.augment = true;
            continue;
        }
        let value = it.next().ok_or(format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--listen" => a.listen = value,
            "--control" => a.control = value,
            "--sim-http" => a.sim_http = value,
            _ => return Err(format!("unknown flag {flag}").into()),
        }
    }
    Ok(a)
}

/// One relay control command; returns its reply line.
fn control(addr: &str, cmd: &str) -> Res<String> {
    let mut s = TcpStream::connect(addr)?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    s.write_all(format!("{cmd}\n").as_bytes())?;
    let mut reply = Vec::new();
    let mut byte = [0u8; 1];
    while s.read(&mut byte)? == 1 && byte[0] != b'\n' && reply.len() < 256 {
        reply.push(byte[0]);
    }
    Ok(String::from_utf8_lossy(&reply).into_owned())
}

/// Bodyless `POST` to the simulator API; returns the status line.
fn sim_post(addr: &str, path: &str) -> Res<String> {
    let mut s = TcpStream::connect(addr)?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    write!(
        s,
        "POST {path} HTTP/1.0\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
    )?;
    let mut buf = [0u8; 256];
    let n = s.read(&mut buf)?;
    let text = String::from_utf8_lossy(&buf[..n]).into_owned();
    Ok(text.lines().next().unwrap_or_default().to_string())
}

fn escape(bytes: &[u8]) -> String {
    bytes.escape_ascii().to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    WaitSync,
    Plug,
    Lower,
    Pause,
    Wake,
    Reboot,
    Cut,
    Settle,
    Done,
}

/// What the run observed, for the final checks.
#[derive(Default)]
struct Seen {
    /// (time, frame, link health when the frame was produced).
    tx: Vec<(u64, String, Health)>,
    events: Vec<(u64, LinkEvent)>,
    /// Index in `tx` of the first frame after the injected `$AB` was received.
    after_reboot: Option<usize>,
    /// Index in `tx` when the core switched to pause, then to the wake run target.
    paused_at: Option<usize>,
    woken_at: Option<usize>,
    /// Time the link went down during the cut.
    down_at: Option<u64>,
    /// Time of the first `Synced` after that.
    resynced_after_cut: Option<u64>,
}

fn main() -> Res<()> {
    let a = args()?;
    let listener = TcpListener::bind(&a.listen)?;
    println!("listening on {} for nova-rapi-relay --esp", a.listen);
    let (mut uart, peer) = listener.accept()?;
    println!("relay connected from {peer}");
    uart.set_read_timeout(Some(Duration::from_millis(10)))?;
    uart.set_nodelay(true)?;

    let start = Instant::now();
    let now_ms = || u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut link = Link::new(LinkConfig::default());
    let mut core = run(16, Start::Unlock);
    let mut next_core_ms = 0u64;
    let mut phase = Phase::WaitSync;
    let mut phase_at = 0u64;
    let mut seen = Seen::default();
    let mut rx_line = Vec::new();
    let mut buf = [0u8; 256];

    while phase != Phase::Done {
        let now = now_ms();
        match uart.read(&mut buf) {
            Ok(0) => return Err("relay closed the connection".into()),
            Ok(n) => {
                for &b in &buf[..n] {
                    rx_line.push(b);
                    if b == b'\r' || rx_line.len() > 120 {
                        println!("{now:>6} RX {}", escape(&rx_line));
                        rx_line.clear();
                    }
                }
                link.handle_bytes(now, &buf[..n]);
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.into()),
        }
        link.handle_tick(now);

        let mut synced = false;
        while let Some(event) = link.poll_event() {
            println!("{now:>6} EV {event:?}");
            match event {
                LinkEvent::Synced { .. } => synced = true,
                // `phase` names the next scripted action: the `$AB` was injected when
                // entering `Cut`, the cut started when entering `Settle`.
                LinkEvent::ControllerRebooted { .. } if phase == Phase::Cut => {
                    seen.after_reboot.get_or_insert(seen.tx.len());
                }
                LinkEvent::Down if phase == Phase::Settle => {
                    seen.down_at.get_or_insert(now);
                }
                _ => {}
            }
            if synced && phase == Phase::Settle && seen.down_at.is_some() {
                seen.resynced_after_cut.get_or_insert(now);
            }
            seen.events.push((now, event));
        }
        if synced || now >= next_core_ms {
            let generation = link.snapshot().sync_generation;
            link.set_target(
                now,
                Target {
                    generation,
                    kind: core,
                },
            );
            next_core_ms = now + 1000;
        }
        while let Some(frame) = link.poll_transmit(now) {
            let text = escape(frame.as_bytes());
            println!("{now:>6} TX {text}");
            if body(&text) == "FE" {
                // Resume decided and sent: back to a plain run target, as the core does.
                core = run(10, Start::Unlock);
            }
            seen.tx.push((now, text, link.health()));
            uart.write_all(frame.as_bytes())?;
        }

        let since = now.saturating_sub(phase_at);
        let next = match phase {
            Phase::WaitSync if link.health() == Health::Up => Some(Phase::Plug),
            Phase::WaitSync if since > 30_000 => {
                println!("FAIL: no resync within 30 s");
                Some(Phase::Done)
            }
            Phase::Plug if since > 2000 => {
                for path in ["/api/ev/connect", "/api/ev/request_charge"] {
                    println!("{now:>6} SIM POST {path}: {}", sim_post(&a.sim_http, path)?);
                }
                Some(Phase::Lower)
            }
            Phase::Lower if since > 6000 => {
                println!("{now:>6} CORE target 16 A -> 10 A");
                core = run(10, Start::Unlock);
                Some(Phase::Pause)
            }
            Phase::Pause if since > 6000 => {
                println!("{now:>6} CORE pause");
                core = TargetKind::Pause;
                seen.paused_at = Some(seen.tx.len());
                Some(Phase::Wake)
            }
            Phase::Wake if since > 5000 => {
                println!("{now:>6} CORE run 10 A, wake");
                core = run(10, Start::Wake);
                seen.woken_at = Some(seen.tx.len());
                Some(Phase::Reboot)
            }
            Phase::Reboot if since > 6000 => {
                let version = link
                    .snapshot()
                    .version
                    .as_ref()
                    .map(|v| v.value.firmware.as_str().to_string())
                    .unwrap_or_else(|| "sim".to_string());
                let cmd = if a.augment {
                    "reboot".to_string()
                } else {
                    format!("inject esp $AB 00 {version}")
                };
                println!("{now:>6} CTL {cmd}: {}", control(&a.control, &cmd)?);
                Some(Phase::Cut)
            }
            Phase::Cut if since > 12_000 => {
                println!("{now:>6} CTL cut 10: {}", control(&a.control, "cut 10")?);
                Some(Phase::Settle)
            }
            Phase::Settle if since > 30_000 => Some(Phase::Done),
            _ => None,
        };
        if let Some(p) = next {
            println!("{now:>6} PHASE {p:?}");
            phase = p;
            phase_at = now;
        }
    }
    report(&link, &seen, a.augment)
}

fn run(current_a: u8, start: Start) -> TargetKind {
    TargetKind::Run { current_a, start }
}

fn body(frame: &str) -> &str {
    let f = frame.strip_prefix('$').unwrap_or(frame);
    f.split(" :").next().unwrap_or(f)
}

fn report(link: &Link, seen: &Seen, augment: bool) -> Res<()> {
    let mut failures = Vec::new();
    let mut check = |ok: bool, what: &str| {
        println!("{} {what}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            failures.push(what.to_string());
        }
    };
    let bodies: Vec<&str> = seen.tx.iter().map(|(_, f, _)| body(f)).collect();
    check(
        seen.events
            .iter()
            .any(|(_, e)| matches!(e, LinkEvent::Synced { .. })),
        "resync completes on the simulator",
    );
    check(bodies.contains(&"SC 10 V"), "target change sends SC 10 V");
    let fe: Vec<usize> = (0..bodies.len()).filter(|&i| bodies[i] == "FE").collect();
    println!(
        "INFO FE at {fe:?}, pause at {:?}, wake at {:?}",
        seen.paused_at, seen.woken_at
    );
    match (seen.paused_at, seen.woken_at) {
        (Some(p), Some(w)) => {
            check(bodies[p..w].contains(&"FS"), "pause target sends FS");
            check(
                fe.len() == 1 && fe[0] >= w,
                "exactly one FE, only after the run target marked wake",
            );
        }
        _ => check(false, "pause and wake steps played"),
    }
    match seen.after_reboot {
        Some(i) => {
            check(
                bodies.get(i) == Some(&"SC 10 V"),
                "first frame after $AB re-sends the target in force (SC 10 V)",
            );
            check(
                bodies.get(i + 1) == Some(&"GV"),
                "then the resync starts with GV",
            );
        }
        None => check(false, "injected $AB seen as a controller reboot"),
    }
    let while_down: Vec<(u64, &str)> = seen
        .tx
        .iter()
        .filter(|(_, _, health)| *health == Health::Down)
        .map(|(t, f, _)| (*t, body(f)))
        .collect();
    println!("INFO frames sent while down: {while_down:?}");
    check(seen.down_at.is_some(), "cut 10 takes the link down");
    check(
        while_down.iter().all(|(_, b)| *b == "GV"),
        "only GV probes while down",
    );
    check(
        seen.resynced_after_cut.is_some() && link.health() == Health::Up,
        "link resyncs after the cut",
    );
    check(
        !bodies
            .iter()
            .any(|b| matches!(*b, "SY 165" | "FD") || b.starts_with("SY 0 ") || b.ends_with(" M")),
        "no SY 165, SY 0 x, FD or SC n M",
    );
    let hb = link.snapshot().heartbeat_available;
    let pulses = bodies.iter().filter(|b| **b == "SY").count();
    let sb = bodies.iter().filter(|b| **b == "SB").count();
    println!(
        "INFO heartbeat_available={hb} pulses={pulses} SB={sb} counters={:?}",
        link.counters()
    );
    if augment {
        let idx = |name: &str| {
            bodies
                .iter()
                .position(|b| b.split(' ').next() == Some(name))
        };
        let syncs = seen
            .events
            .iter()
            .filter(|(_, e)| matches!(e, LinkEvent::Synced { .. }))
            .count();
        let configure = bodies.iter().filter(|b| b.starts_with("SY ")).count();
        check(hb, "heartbeat available (augmented relay)");
        check(idx("GY").is_some(), "resync reads GY");
        check(
            configure == 1 && syncs >= 2,
            "SY <interval> 6 sent once (first sync); later resyncs find GY equal and skip it",
        );
        if let Some(i) = seen.after_reboot {
            check(
                bodies[i..].contains(&"GY") && !bodies[i..].iter().any(|b| b.starts_with("SY ")),
                "after $AB the resync reads GY (kept in EEPROM) and sends no SY <interval> 6",
            );
        }
        check(
            bodies.iter().any(|b| b.starts_with("SV ")),
            "SV sent (accepted: resync completes)",
        );
        let pulse_times: Vec<u64> = seen
            .tx
            .iter()
            .filter(|(_, f, _)| body(f) == "SY")
            .map(|(t, _, _)| *t)
            .collect();
        let gaps: Vec<u64> = pulse_times.windows(2).map(|w| w[1] - w[0]).collect();
        println!("INFO pulse gaps (ms): {gaps:?}");
        check(pulse_times.len() >= 2, "heartbeat pulses are sent");
        // Period is interval / 3; the first pulse after a resync may come sooner, and none while down.
        let period = 1000 * u64::from(LinkConfig::default().heartbeat_interval_s) / 3;
        check(
            gaps.iter().filter(|g| **g <= period + 1500).count() >= 1,
            "pulses sent every interval / 3 while up",
        );
        match (idx("SB"), idx("SV")) {
            (Some(sb), Some(sv)) => {
                let before = |n: &str| idx(n).is_some_and(|i| i < sb);
                check(
                    sv < sb && before("GE") && before("GC") && before("GS"),
                    "first SB comes after SV and the GE/GC/GS reads (last step of the resync)",
                );
                check(
                    pulse_times.first().is_none_or(|t| {
                        seen.tx
                            .iter()
                            .position(|(tt, f, _)| tt == t && body(f) == "SY")
                            .unwrap_or(0)
                            > sb
                    }),
                    "no pulse before SB",
                );
            }
            _ => check(false, "SB and SV sent"),
        }
    } else {
        check(
            !hb && pulses == 0 && sb == 0,
            "heartbeat unavailable: no pulse, no SB (fail closed)",
        );
    }
    if failures.is_empty() {
        println!("RESULT ok");
        Ok(())
    } else {
        Err(format!("{} check(s) failed: {failures:?}", failures.len()).into())
    }
}
