//! L2 host harness for the charger core (change `m1-charge-control`, tasks 6.3 and 6.4):
//! runs `evse_core::charger::Charger` (link, resolver, run state, minimum off time) on the
//! PC against `nova-rapi-relay --strict` and the OpenEVSE_Emulator, without the ESP32.
//!
//! The example listens on TCP for the relay's ESP side, drives the charger with a wall
//! clock and plays a fixed script through user commands, the simulator HTTP API and the
//! relay control port. Every frame and event is printed with its time; every frame is
//! checked as it is sent (no `$SC n V` above the user limit handed in and the installer
//! maximum, not the core's own `permitted_ma`; no forbidden command; no `$FE`/`$SB` while
//! Off), and each step checks its expected outcome. Any failed check makes the exit code
//! non-zero.
//!
//! With `--augment` (relay `--augment`: heartbeat, `$SV`, `$SB`, `$FF` emulated):
//! 1. resync, EV plugged, charge at 16 A (`$SB` after the 30 s minimum off time from
//!    Nova's start, design D11 owner decision Q5);
//! 2. `SetMode(Off)` → `$FS` within 2000 ms and the simulator sleeping;
//!    `SetMode(Normal)` → `$FE` once the minimum off time from the `$FS` ends;
//! 3. limit 10000 mA → `$SC 10 V`;
//! 4. `$AN 0` (button owned through `$FF B 0`) → `$FS`; a press inside the window is
//!    refused (`ResumeRefusedTooSoon`), one after it → `$FE`;
//! 5. relay `reboot lock` mid-charge → resync, `$SB` 30 s after the reboot (D11), no
//!    `$FS`/`$FE`;
//! 6. `cut 10` → down, resync, no `$FE`;
//! 7. external stop (task 6.4): the simulator sleeps by itself (`POST /api/evse/disable`),
//!    then `cut 10` and `reboot lock`: status "paused externally", no `$FE`/`$SB`;
//! 8. Normal → Normal leaves it alone; Off then Normal resumes it (owner decision
//!    2026-12-13, Q1 reversed): exactly one `$FE`, charging again.
//!
//! Without `--augment` the simulator has no heartbeat: Nova must fail closed (heartbeat
//! gate closed, no `$FE`, no `$SB`, no pulse) across Off/Normal, `$AB` and a cut. After
//! Normal it waits past the minimum off time and the resume dwell before the `$AB`, so a
//! resume the closed gate failed to hold would show.
//!
//! ```sh
//! cargo run -p evse-core --example charger_host -- [--listen 127.0.0.1:5556] \
//!     [--control 127.0.0.1:5558] [--sim-http 127.0.0.1:8080] [--augment]
//! ```
use std::error::Error;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use evse_core::charger::{
    ButtonAction, ChargeStatus, Charger, ChargerConfig, Command, EventKind, Mode, PauseCause,
    PausedBy, RfidPolicy, UserSettings, MIN_OFF_MS,
};
use evse_core::constraints::Gate;
use rapi::link::Health;

type Res<T> = Result<T, Box<dyn Error>>;

const INSTALLER_MAX_MA: u32 = 32_000;

struct Args {
    listen: String,
    control: String,
    sim_http: String,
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

/// HTTP/1.0 request to the simulator API; returns the whole response (bounded).
fn sim_http(addr: &str, method: &str, path: &str) -> Res<String> {
    let mut s = TcpStream::connect(addr)?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    let body = if method == "POST" { "{}" } else { "" };
    write!(
        s,
        "{method} {path} HTTP/1.0\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )?;
    let mut text = Vec::new();
    s.take(64 * 1024).read_to_end(&mut text)?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

fn body(frame: &str) -> &str {
    let f = frame.strip_prefix('$').unwrap_or(frame);
    let f = f.split('^').next().unwrap_or(f);
    f.split(" :").next().unwrap_or(f)
}

struct Host {
    ch: Charger,
    uart: TcpStream,
    start: Instant,
    a: Args,
    /// (time, body) of every frame sent.
    tx: Vec<(u64, String)>,
    /// Ground truth for the `$SC` bound: the user limit as handed in.
    user_limit_ma: u32,
    events: Vec<(u64, EventKind)>,
    failures: Vec<String>,
    rx_line: Vec<u8>,
}

impl Host {
    fn now(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn check(&mut self, ok: bool, what: &str) {
        println!(
            "{:>7} {} {what}",
            self.now(),
            if ok { "PASS" } else { "FAIL" }
        );
        if !ok {
            self.failures.push(what.to_string());
        }
    }

    /// One loop turn: bytes in, tick, events, frames out (each checked as it is sent).
    fn turn(&mut self) -> Res<()> {
        let mut buf = [0u8; 256];
        let now = self.now();
        match self.uart.read(&mut buf) {
            Ok(0) => return Err("relay closed the connection".into()),
            Ok(n) => {
                let rx = buf.get(..n).unwrap_or_default();
                for &b in rx {
                    self.rx_line.push(b);
                    if b == b'\r' || self.rx_line.len() > 120 {
                        println!("{now:>7} RX {}", self.rx_line.escape_ascii());
                        self.rx_line.clear();
                    }
                }
                self.ch.handle_bytes(now, rx);
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(e) => return Err(e.into()),
        }
        let now = self.now();
        self.ch.handle_tick(now);
        while let Some(e) = self.ch.poll_event() {
            println!("{now:>7} EV {:?}", e.kind);
            self.events.push((now, e.kind));
        }
        while let Some(frame) = self.ch.poll_transmit(now) {
            let text = frame.as_bytes().escape_ascii().to_string();
            println!("{now:>7} TX {text}");
            let b = body(&text).to_string();
            self.check_frame(&b);
            self.tx.push((now, b));
            self.uart.write_all(frame.as_bytes())?;
        }
        Ok(())
    }

    fn check_frame(&mut self, b: &str) {
        let st = self.ch.state(self.now());
        let mut tokens = b.split(' ');
        let name = tokens.next().unwrap_or_default();
        if name == "SC" {
            let n: u32 = tokens
                .next()
                .and_then(|t| t.parse().ok())
                .unwrap_or(u32::MAX);
            let volatile = tokens.next() == Some("V");
            // The comms-loss value (6 A) is always allowed.
            let bound_ma = self.user_limit_ma.clamp(6000, INSTALLER_MAX_MA);
            if !volatile || n.saturating_mul(1000) > bound_ma {
                self.check(false, &format!("{b} within {bound_ma} mA, volatile"));
            }
        }
        if matches!(name, "FD" | "FC" | "Z0" | "SK") || b == "SY 165" {
            self.check(false, &format!("forbidden frame {b}"));
        }
        if matches!(name, "FE" | "SB") && st.settings.mode == Mode::Off {
            self.check(false, &format!("{b} while mode Off"));
        }
    }

    /// Run the loop for `ms`.
    fn run_for(&mut self, ms: u64) -> Res<()> {
        let end = self.now() + ms;
        while self.now() < end {
            self.turn()?;
        }
        Ok(())
    }

    /// Run until `cond` holds, at most `ms`; returns whether it held.
    fn wait_until(&mut self, ms: u64, mut cond: impl FnMut(&Host) -> bool) -> Res<bool> {
        let end = self.now() + ms;
        while self.now() < end {
            self.turn()?;
            if cond(self) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn command(&mut self, cmd: Command) {
        let now = self.now();
        let r = self.ch.command(now, cmd);
        println!("{now:>7} CMD {cmd:?}: {r:?}");
        if r.is_err() {
            self.check(false, &format!("{cmd:?} accepted"));
        } else if let Command::SetPermanentLimit { limit_ma } = cmd {
            self.user_limit_ma = limit_ma;
        }
    }

    fn ctl(&mut self, cmd: &str) -> Res<()> {
        let reply = control(&self.a.control, cmd)?;
        println!("{:>7} CTL {cmd}: {reply}", self.now());
        Ok(())
    }

    fn sim(&mut self, method: &str, path: &str) -> Res<String> {
        let reply = sim_http(&self.a.sim_http, method, path)?;
        let status = reply.lines().next().unwrap_or_default().to_string();
        println!("{:>7} SIM {method} {path}: {status}", self.now());
        Ok(reply)
    }

    /// The simulator reports state 0xFE (sleeping) on its own API.
    fn sim_sleeping(&mut self) -> Res<bool> {
        let reply = self.sim("GET", "/api/evse/status")?;
        Ok(reply.replace(' ', "").contains("\"state\":254"))
    }

    fn status(&self) -> ChargeStatus {
        self.ch.state(self.now()).status
    }

    fn controller_state(&self) -> Option<u8> {
        self.ch.link().snapshot().state.map(|o| o.value)
    }

    fn sent_since(&self, from: usize, name: &str) -> usize {
        self.tx
            .get(from..)
            .unwrap_or_default()
            .iter()
            .filter(|(_, b)| b.split(' ').next() == Some(name))
            .count()
    }

    fn time_of(&self, from: usize, b: &str) -> Option<u64> {
        let tail = self.tx.get(from..).unwrap_or_default();
        tail.iter().find(|(_, s)| s == b).map(|(t, _)| *t)
    }

    fn event_since(&self, t: u64, pred: impl Fn(&EventKind) -> bool) -> bool {
        self.events.iter().any(|(at, e)| *at >= t && pred(e))
    }

    fn healthy(&self) -> bool {
        self.ch.link().health() == Health::Up
    }

    /// Wait for a link cut to take the link down, then for the resync.
    fn cut(&mut self, what: &str) -> Res<()> {
        self.ctl("cut 10")?;
        let down = self.wait_until(15_000, |h| h.ch.link().health() == Health::Down)?;
        self.check(down, &format!("{what}: cut 10 takes the link down"));
        let up = self.wait_until(30_000, Host::healthy)?;
        self.check(up, &format!("{what}: link resyncs after the cut"));
        Ok(())
    }

    /// Relay-simulated controller reboot (`$AB`), then wait for the resync.
    fn reboot(&mut self, what: &str) -> Res<()> {
        let t = self.now();
        self.ctl(if self.a.augment {
            "reboot lock"
        } else {
            "inject esp $AB 00 8.2.3"
        })?;
        let seen = self.wait_until(5000, |h| {
            h.event_since(t, |e| matches!(e, EventKind::ControllerRebooted { .. }))
        })?;
        self.check(seen, &format!("{what}: $AB seen as a controller reboot"));
        let up = self.wait_until(30_000, Host::healthy)?;
        self.check(up, &format!("{what}: link resyncs after the reboot"));
        Ok(())
    }
}

fn main() -> Res<()> {
    let a = args()?;
    let listener = TcpListener::bind(&a.listen)?;
    println!("listening on {} for nova-rapi-relay --esp", a.listen);
    let (uart, peer) = listener.accept()?;
    println!("relay connected from {peer}");
    uart.set_read_timeout(Some(Duration::from_millis(10)))?;
    uart.set_nodelay(true)?;
    let settings = UserSettings {
        mode: Mode::Normal,
        permanent_ma: 16_000,
        temporary: None,
    };
    let user_limit_ma = settings.permanent_ma;
    let augment = a.augment;
    let mut ch = Charger::new(ChargerConfig::new(INSTALLER_MAX_MA), settings);
    // No badge record.
    ch.restore_rfid(RfidPolicy::FREE);
    let mut h = Host {
        ch,
        uart,
        start: Instant::now(),
        a,
        tx: Vec::new(),
        user_limit_ma,
        events: Vec::new(),
        failures: Vec::new(),
        rx_line: Vec::new(),
    };
    let up = h.wait_until(30_000, Host::healthy)?;
    h.check(up, "resync completes on the simulator");
    if up {
        for path in [
            "/api/evse/enable",
            "/api/ev/connect",
            "/api/ev/request_charge",
        ] {
            h.sim("POST", path)?;
        }
        if augment {
            augmented(&mut h)?;
        } else {
            fail_closed(&mut h)?;
        }
    }
    let n = h.failures.len();
    println!("INFO counters={:?}", h.ch.link().counters());
    if n == 0 {
        println!("RESULT ok");
        Ok(())
    } else {
        Err(format!("{n} check(s) failed: {:?}", h.failures).into())
    }
}

fn charging(h: &Host) -> bool {
    h.status() == ChargeStatus::Charging && h.controller_state() == Some(0x03)
}

fn augmented(h: &mut Host) -> Res<()> {
    // 1. Charge at 16 A; the boot lock is released once the window from Nova's start ends.
    let ok = h.wait_until(MIN_OFF_MS + 30_000, charging)?;
    h.check(ok, "charging at 16 A after the resync");
    let sb = h.time_of(0, "SB");
    h.check(h.time_of(0, "SC 16 V").is_some(), "SC 16 V sent");
    println!("INFO first SB at {sb:?} (none if the relay started unlocked)");
    h.check(
        sb.is_none_or(|t| t >= MIN_OFF_MS),
        "SB not before 30000 ms from Nova's start (D11, Q5)",
    );
    h.check(
        h.ch.state(h.now()).button_owned,
        "button owned ($FF B 0 accepted by the relay)",
    );

    // 2. Off, then Normal.
    let from = h.tx.len();
    let t = h.now();
    h.command(Command::SetMode(Mode::Off));
    let ok = h.wait_until(2000, |h| h.sent_since(from, "FS") > 0)?;
    h.check(ok, "SetMode(Off): FS within 2000 ms");
    let fs = h.time_of(from, "FS").unwrap_or(t);
    let ok = h.wait_until(5000, |h| h.controller_state() == Some(0xFE))?;
    let sim = h.sim_sleeping()?;
    h.check(ok && sim, "SetMode(Off): the simulator sleeps");
    h.check(
        h.status() == nova(PauseCause::ModeOff),
        "status: paused by Nova (mode Off)",
    );
    h.run_for(3000)?;
    let from = h.tx.len();
    h.command(Command::SetMode(Mode::Normal));
    let ok = h.wait_until(MIN_OFF_MS + 10_000, |h| h.sent_since(from, "FE") > 0)?;
    h.check(ok, "SetMode(Normal): FE");
    let fe = h.time_of(from, "FE").unwrap_or(0);
    h.check(
        fe >= fs + MIN_OFF_MS,
        "FE not before 30000 ms after the FS (D11)",
    );
    let ok = h.wait_until(10_000, charging)?;
    h.check(ok, "charging again after FE");

    // 3. Lower the limit.
    let from = h.tx.len();
    h.command(Command::SetPermanentLimit { limit_ma: 10_000 });
    let ok = h.wait_until(2000, |h| h.time_of(from, "SC 10 V").is_some())?;
    h.check(ok, "limit 10000 mA: SC 10 V within 2000 ms");

    // 4. Button: pause, refused resume inside the window, resume after it.
    let from = h.tx.len();
    h.ctl("inject esp $AN 0")?;
    let ok = h.wait_until(3000, |h| h.sent_since(from, "FS") > 0)?;
    h.check(ok, "button press while charging: FS");
    // The simulator sends no `$AT`: Nova sees the sleep at its next `$GS` poll, and the
    // window runs from that observed transition (D11).
    let ok = h.wait_until(10_000, |h| h.controller_state() == Some(0xFE))?;
    h.check(ok, "button pause: the simulator sleeps");
    let slept = h.now();
    h.run_for(5000)?;
    let t = h.now();
    h.ctl("inject esp $AN 0")?;
    let refused = h.wait_until(3000, |h| {
        h.event_since(t, |e| {
            matches!(
                e,
                EventKind::Button {
                    action: ButtonAction::ResumeRefusedTooSoon,
                    ..
                }
            )
        })
    })?;
    h.check(
        refused,
        "button press inside the window: ResumeRefusedTooSoon",
    );
    let wait = (slept + MIN_OFF_MS + 2000).saturating_sub(h.now());
    h.run_for(wait)?;
    h.check(h.sent_since(from, "FE") == 0, "no FE inside the window");
    h.ctl("inject esp $AN 0")?;
    let ok = h.wait_until(5000, |h| h.sent_since(from, "FE") > 0)?;
    h.check(ok, "button press after the window: FE");
    let ok = h.wait_until(10_000, charging)?;
    h.check(ok, "charging again after the button resume");

    // 5. Controller reboot with the boot lock, mid-charge: the minimum off time starts at
    // the reboot (safety review 6.6 item 1, owner decision Q5).
    let from = h.tx.len();
    let rebooted = h.now();
    h.reboot("reboot lock")?;
    let ok = h.wait_until(MIN_OFF_MS + 10_000, |h| h.sent_since(from, "SB") > 0)?;
    h.check(ok, "reboot lock: SB after the resync");
    let sb = h.time_of(from, "SB").unwrap_or(0);
    h.check(
        sb >= rebooted + MIN_OFF_MS,
        "reboot lock: SB not before 30000 ms after the reboot (D11)",
    );
    h.run_for(5000)?;
    h.check(
        h.sent_since(from, "FS") + h.sent_since(from, "FE") == 0,
        "reboot lock: no FS/FE pair",
    );
    h.check(charging(h), "reboot lock: still charging");

    // 6. Link cut.
    let from = h.tx.len();
    h.cut("cut")?;
    h.run_for(10_000)?;
    h.check(h.sent_since(from, "FE") == 0, "cut: recovery without FE");
    h.check(charging(h), "cut: still charging");

    // 7. External stop (task 6.4): the simulator sleeps by itself.
    let from = h.tx.len();
    h.sim("POST", "/api/evse/disable")?;
    let ok = h.wait_until(10_000, |h| h.status() == external())?;
    h.check(ok, "external stop: status paused externally");
    h.run_for(5000)?;
    h.cut("external stop")?;
    h.run_for(5000)?;
    h.reboot("external stop")?;
    h.run_for(MIN_OFF_MS + 5000)?;
    h.check(
        h.sent_since(from, "FE") + h.sent_since(from, "SB") == 0,
        "external stop: no FE/SB across cut 10 and reboot lock",
    );
    h.check(
        h.status() == external(),
        "external stop: still paused externally",
    );
    let sim = h.sim_sleeping()?;
    h.check(sim, "external stop: the simulator still sleeps");

    // 8. A Normal that does not leave Off is no resume; Off then Normal is.
    h.command(Command::SetMode(Mode::Normal));
    h.run_for(10_000)?;
    h.check(
        h.sent_since(from, "FE") + h.sent_since(from, "SB") == 0 && h.status() == external(),
        "Normal → Normal: external stop kept, no FE/SB",
    );
    let from = h.tx.len();
    h.command(Command::SetMode(Mode::Off));
    h.run_for(3000)?;
    h.command(Command::SetMode(Mode::Normal));
    let ok = h.wait_until(MIN_OFF_MS + 10_000, charging)?;
    h.check(ok, "Off then Normal: charging again");
    h.run_for(5000)?;
    h.check(
        h.sent_since(from, "FE") == 1,
        "Off then Normal: exactly one FE",
    );
    Ok(())
}

fn fail_closed(h: &mut Host) -> Res<()> {
    let gate_closed = |h: &Host| {
        h.ch.state(h.now())
            .closed
            .contains(Gate::HeartbeatUnavailable)
            && h.status() == nova(PauseCause::Gate)
    };
    let ok = h.wait_until(10_000, gate_closed)?;
    h.check(
        ok,
        "no heartbeat: status paused by Nova, heartbeat gate closed",
    );
    h.command(Command::SetMode(Mode::Off));
    h.run_for(5000)?;
    h.command(Command::SetMode(Mode::Normal));
    // Past the minimum off time and the dwell: a resume the closed gate failed to hold
    // would be sent here (code review C6).
    let dwell_ms = u64::from(h.ch.config().resume_dwell_ms);
    h.run_for(MIN_OFF_MS + dwell_ms + 5000)?;
    h.check(
        h.tx.iter()
            .all(|(_, b)| !matches!(b.split(' ').next(), Some("FE" | "SB" | "SY"))),
        "Off then Normal without heartbeat: no FE, SB or SY before the $AB",
    );
    h.reboot("bare $AB")?;
    h.run_for(5000)?;
    h.cut("bare")?;
    h.run_for(MIN_OFF_MS)?;
    // The injected `$AB` leaves the simulator asleep with no `$AT 00`: that first reading
    // is an external stop (design D5), which the status ranks first (D9). The closed gate
    // is still reported.
    let st = h.ch.state(h.now());
    h.check(
        st.closed.contains(Gate::HeartbeatUnavailable)
            && matches!(st.status, ChargeStatus::Paused { .. }),
        "still paused, heartbeat gate reported closed",
    );
    h.check(
        h.sent_since(0, "FE") + h.sent_since(0, "SB") == 0,
        "fail closed: no FE, no SB",
    );
    h.check(
        h.tx.iter().all(|(_, b)| b.split(' ').next() != Some("SY")),
        "fail closed: no heartbeat pulse",
    );
    Ok(())
}

fn nova(cause: PauseCause) -> ChargeStatus {
    ChargeStatus::Paused {
        by: PausedBy::Nova(cause),
    }
}

fn external() -> ChargeStatus {
    ChargeStatus::Paused {
        by: PausedBy::External,
    }
}
