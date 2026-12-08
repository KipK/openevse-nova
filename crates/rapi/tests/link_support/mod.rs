//! Fake controller and virtual-clock harness for the link tests.
//!
//! The fake answers in the real controller formats (seq echo, `^XK` checksum, CR only)
//! and models what the link scenarios need: heartbeat supervision with its timer and
//! fallback, boot lock on/off, the volatile voltage reset at boot, the PP cable clamp,
//! `$FF` flag writes, `$NK` for commands not compiled in, and one-shot reply overrides. It is
//! not a protocol oracle: golden frames remain the reference for formats.
//!
//! The harness checks the spec "Link output invariants" on every emitted frame (see
//! [`Harness::check_invariants`]). The `evse-core` end-to-end tests include this module by
//! `#[path]` and drive the link with the constraint resolver through [`CoreFn`].
#![allow(dead_code)]

use rapi::link::{Health, Link, LinkConfig, LinkEvent, Rejected, RequestId, Target, TargetKind};
use rapi::Feature;
use rapi::{checksum, decode, Event, Inbound, LineReader, ReplyKind};

/// `$FF` letter → (`$GE` bit, bit set means disabled, safety check), from the ECF defines
/// of the controller headers (see `rapi::link::variant`). Independent copy for the fake
/// and the invariant checker.
pub fn ff_letter(letter: &str) -> Option<(u16, bool, bool)> {
    Some(match letter {
        "B" => (0x8000, true, false),
        "D" => (0x0002, true, true),
        "V" => (0x0004, true, true),
        "G" => (0x0008, true, true),
        "R" => (0x0010, true, true),
        "F" => (0x0200, true, true),
        "T" => (0x0400, true, true),
        "P" => (0x0040, false, true),
        "Z" => (0x0800, true, true),
        "L" => (0x2000, true, true),
        "O" => (0x4000, true, true),
        _ => return None,
    })
}

/// `$AB` postcodes meaning POST failed (v9 `main.cpp`; 0x11 on SAMD). Independent copy.
pub const POST_FAILURE_CODES: [u8; 4] = [0x07, 0x08, 0x09, 0x11];

/// One-shot reply override for the next command with a given name.
#[derive(Clone, Debug)]
pub enum Override {
    /// No reply at all.
    Mute,
    /// `$NK^XX`: the controller could not read the command.
    BareNak,
    /// `$OK <data> :SS`.
    Ok(&'static str),
    /// `$NK <data> :SS`.
    Nk(&'static str),
    /// The command is executed but its reply is lost.
    ReplyLost,
}

#[derive(Clone, Debug)]
pub struct FakeController {
    pub version: &'static str,
    pub heartbeat_supported: bool,
    pub hb_interval_s: u16,
    pub hb_fallback_a: u8,
    pub hb_trigger: u16,
    pub hb_last_pulse_ms: u64,
    /// Voltmeter build: `$SV` is not compiled in and `$GG` reports a measured voltage.
    pub voltmeter: bool,
    pub boot_lock_enabled: bool,
    pub boot_locked: bool,
    pub eeprom_max_a: u8,
    /// PP cable rating; clamps the maximum in states B/C when PP is active.
    pub pp_cable_a: Option<u8>,
    pub capacity_a: u8,
    pub voltage_mv: u32,
    pub state: u8,
    pub elapsed_s: u32,
    pub ge_flags: u16,
    /// Command names answered `$NK :SS` (not compiled in).
    pub absent: Vec<&'static str>,
    /// Drop every frame without reply (cut line).
    pub mute: bool,
    overrides: Vec<(&'static str, Override)>,
    /// Every frame body received (without seq), with its time.
    pub log: Vec<(u64, String)>,
}

impl FakeController {
    /// v9 controller already running and charging at 32 A, heartbeat configured 30 s / 6 A
    /// and pulsed at t = 0, boot lock enabled and already released, `$SV 230000` applied
    /// by a previous Nova run.
    pub fn charging_v9() -> FakeController {
        FakeController {
            version: "9.0.0.core",
            heartbeat_supported: true,
            hb_interval_s: 30,
            hb_fallback_a: 6,
            hb_trigger: 0,
            hb_last_pulse_ms: 0,
            voltmeter: false,
            boot_lock_enabled: true,
            boot_locked: false,
            eeprom_max_a: 32,
            pp_cable_a: None,
            capacity_a: 32,
            voltage_mv: 230_000,
            state: 0x03,
            elapsed_s: 100,
            ge_flags: 0,
            absent: Vec::new(),
            mute: false,
            overrides: Vec::new(),
            log: Vec::new(),
        }
    }

    pub fn idle_v9() -> FakeController {
        FakeController {
            state: 0x01,
            elapsed_s: 0,
            ..FakeController::charging_v9()
        }
    }

    /// Overrides not consumed yet.
    pub fn pending_overrides(&self) -> usize {
        self.overrides.len()
    }

    /// The next command named `name` gets `reply` instead of its normal answer.
    pub fn override_next(&mut self, name: &'static str, reply: Override) {
        self.overrides.push((name, reply));
    }

    pub fn v8(&self) -> bool {
        self.version.starts_with("8.")
    }

    /// `GetMaxCurrentCapacity()`: EEPROM maximum, PP-clamped in B/C (design D11).
    pub fn max_a(&self) -> u8 {
        let pp_active = if self.v8() {
            self.version.ends_with(".T2")
        } else {
            self.ge_flags & 0x0040 != 0
        };
        match self.pp_cable_a {
            Some(cable) if pp_active && matches!(self.state, 0x02 | 0x03) => {
                cable.min(self.eeprom_max_a)
            }
            _ => self.eeprom_max_a,
        }
    }

    fn vflags(&self) -> u16 {
        let mut v = 0;
        if self.boot_locked {
            v |= 0x4000;
        }
        if self.state == 0x03 {
            v |= 0x0040;
        }
        v
    }

    /// Heartbeat supervision timer: on expiry the current drops to the fallback, if lower.
    pub fn tick(&mut self, now_ms: u64) {
        let interval_ms = u64::from(self.hb_interval_s) * 1000;
        if self.heartbeat_supported
            && self.hb_interval_s > 0
            && self.hb_trigger != 2
            && now_ms > self.hb_last_pulse_ms + interval_ms
        {
            self.hb_trigger = 2;
            self.capacity_a = self.capacity_a.min(self.hb_fallback_a);
        }
    }

    /// Power cycle. Returns the `$AB` frame (callers may drop it to model a lost notice).
    pub fn reboot(&mut self, now_ms: u64, state_after: u8) -> Vec<u8> {
        self.reboot_with_postcode(now_ms, state_after, 0x00)
    }

    /// Power cycle whose POST reports `postcode`. A POST failure (07, 08, 09, 11) leaves
    /// the controller in that fault state, still serving RAPI (`UL_COMPLIANT` POST loop).
    pub fn reboot_with_postcode(&mut self, now_ms: u64, state_after: u8, postcode: u8) -> Vec<u8> {
        let state_after = if POST_FAILURE_CODES.contains(&postcode) {
            postcode
        } else {
            state_after
        };
        self.capacity_a = self.eeprom_max_a;
        self.voltage_mv = 240_000;
        self.boot_locked = self.boot_lock_enabled;
        self.hb_trigger = 0;
        self.hb_last_pulse_ms = now_ms;
        self.state = state_after;
        self.elapsed_s = 0;
        let mut bytes = line(&format!("AB {postcode:02X} {}", self.version));
        // v9 prints a junk line after `$AB`.
        bytes.extend_from_slice(b"0\r\n");
        bytes
    }

    /// Answer one frame. Panics on a malformed frame: the link must emit only valid ones.
    pub fn on_frame(&mut self, now_ms: u64, frame: &[u8]) -> Vec<u8> {
        self.tick(now_ms);
        let (body, seq) = parse_frame(frame);
        self.log.push((now_ms, body.clone()));
        if self.mute {
            return Vec::new();
        }
        let tokens: Vec<&str> = body.split(' ').collect();
        let name = tokens[0];
        if let Some(i) = self.overrides.iter().position(|(n, _)| *n == name) {
            let (_, o) = self.overrides.remove(i);
            return match o {
                Override::Mute => Vec::new(),
                Override::BareNak => line("NK"),
                Override::Ok(data) => reply(true, data, seq),
                Override::Nk(data) => reply(false, data, seq),
                Override::ReplyLost => {
                    let _ = self.execute(now_ms, &tokens);
                    Vec::new()
                }
            };
        }
        if self.absent.contains(&name) {
            return reply(false, "", seq);
        }
        let (ok, data) = self.execute(now_ms, &tokens);
        reply(ok, &data, seq)
    }

    fn execute(&mut self, now_ms: u64, tokens: &[&str]) -> (bool, String) {
        let hb = |c: &FakeController| {
            format!("{} {} {}", c.hb_interval_s, c.hb_fallback_a, c.hb_trigger)
        };
        match tokens {
            ["GV"] => (true, format!("{} 5.2.1", self.version)),
            ["GY"] if self.heartbeat_supported => (true, hb(self)),
            ["SY"] if self.heartbeat_supported => {
                self.hb_last_pulse_ms = now_ms;
                (self.hb_trigger != 2, hb(self))
            }
            ["SY", i, a] if self.heartbeat_supported => {
                self.hb_interval_s = i.parse().unwrap();
                self.hb_fallback_a = a.parse().unwrap();
                self.hb_trigger = 0;
                self.hb_last_pulse_ms = now_ms;
                (true, hb(self))
            }
            ["SV", mv] if !self.voltmeter => {
                self.voltage_mv = mv.parse().unwrap();
                (true, String::new())
            }
            ["GE"] => (true, format!("{} {:04x}", self.capacity_a, self.ge_flags)),
            ["GC"] => (true, format!("6 80 {} {}", self.capacity_a, self.max_a())),
            ["GS"] => (
                true,
                format!(
                    "{:02x} {} {:02x} {:04x}",
                    self.state,
                    self.elapsed_s,
                    0x01,
                    self.vflags()
                ),
            ),
            ["GG"] => {
                let mv = if self.voltmeter {
                    238_000
                } else {
                    self.voltage_mv
                };
                let ma = if self.state == 0x03 {
                    u32::from(self.capacity_a) * 1000
                } else {
                    0
                };
                (true, format!("{ma} {mv}"))
            }
            ["GU"] => (true, "3600 12".to_string()),
            ["GP"] => (true, "250 -2560 -2560".to_string()),
            ["SC", n, "V"] => {
                let n: u8 = n.parse().unwrap();
                if n > self.max_a() {
                    self.capacity_a = self.max_a();
                    (false, self.capacity_a.to_string())
                } else {
                    self.capacity_a = n;
                    (true, n.to_string())
                }
            }
            ["FS"] => {
                self.state = 0xFE;
                (true, String::new())
            }
            ["FE"] => {
                if self.state == 0xFE {
                    self.state = 0x03;
                }
                (true, String::new())
            }
            ["FF", letter, v] => {
                let v9_only = matches!(*letter, "L" | "O" | "P" | "Z");
                match ff_letter(letter) {
                    Some((bit, inverted, _)) if !(self.v8() && v9_only) => {
                        let enabled = *v == "1";
                        if enabled != inverted {
                            self.ge_flags |= bit;
                        } else {
                            self.ge_flags &= !bit;
                        }
                        (true, String::new())
                    }
                    _ => (false, String::new()),
                }
            }
            ["SB"] => {
                if matches!(self.state, 0x04..=0x0B | 0x0E..=0x11) {
                    (true, "1".to_string())
                } else {
                    self.boot_locked = false;
                    (true, "0".to_string())
                }
            }
            _ => (false, String::new()),
        }
    }
}

/// A received line `$<body>^XK\r`.
pub fn line(body: &str) -> Vec<u8> {
    let mut l = format!("${body}").into_bytes();
    let sum = checksum(&l);
    l.extend_from_slice(format!("^{sum:02X}\r").as_bytes());
    l
}

fn reply(ok: bool, data: &str, seq: u8) -> Vec<u8> {
    let status = if ok { "OK" } else { "NK" };
    if data.is_empty() {
        line(&format!("{status} :{seq:02X}"))
    } else {
        line(&format!("{status} {data} :{seq:02X}"))
    }
}

/// Split an emitted frame into its body (`SC 16 V`) and sequence id, checking the framing.
pub fn parse_frame(frame: &[u8]) -> (String, u8) {
    let text = std::str::from_utf8(frame).expect("ASCII frame");
    let text = text.strip_suffix('\r').expect("CR terminator");
    assert!(!text.contains(['\r', '\n']), "single line: {text:?}");
    let (covered, sum) = text.rsplit_once('^').expect("checksum");
    assert_eq!(
        u8::from_str_radix(sum, 16).expect("hex checksum"),
        checksum(covered.as_bytes()),
        "checksum of {text:?}"
    );
    let covered = covered.strip_prefix('$').expect("starts with $");
    let (body, seq) = covered.rsplit_once(" :").expect("sequence id");
    (
        body.to_string(),
        u8::from_str_radix(seq, 16).expect("hex seq"),
    )
}

#[derive(Clone, Debug)]
pub struct Sent {
    pub at_ms: u64,
    pub body: String,
    pub seq: u8,
}

#[derive(Clone, Debug)]
pub struct Logged {
    pub at_ms: u64,
    /// Number of frames sent when the event was drained (orders events among frames).
    pub sent_before: usize,
    pub event: LinkEvent,
}

/// A core that computes its target from the link at each refresh. Returns the target and
/// the highest current it permits (mA). While synced, every `$SC n V` must satisfy
/// n × 1000 ≤ the value of the latest refresh. The re-send after a controller reboot
/// (link not synced, core targets ignored) is checked against the value that came with
/// the target in force instead (and against 6 A when not vouched for, see
/// `check_invariants`): a resolution below 6 A while the link is down is a pause the link
/// has not accepted yet.
pub type CoreFn = Box<dyn FnMut(&Link, u64) -> (TargetKind, u32)>;

/// Link + fake controller + virtual clock + a simple core that refreshes its target at
/// 1 Hz and right after every `Synced`.
pub struct Harness {
    pub link: Link,
    pub ctl: FakeController,
    pub now: u64,
    pub sent: Vec<Sent>,
    pub events: Vec<Logged>,
    /// Fixed core target. Ignored when `core_fn` is set.
    pub core: Option<TargetKind>,
    /// Computed core target (e.g. the constraint resolver).
    pub core_fn: Option<CoreFn>,
    /// Ceiling returned by the last `core_fn` call.
    pub core_ceiling_ma: Option<u32>,
    /// Ceiling of the last target the link accepted (the target in force).
    pub accepted_ceiling_ma: Option<u32>,
    next_core_ms: u64,
    /// Last time a target was handed over while it could be accepted.
    pub last_accepted_ms: Option<u64>,
    /// The target in force as the harness handed it in (normalized like the link does):
    /// the checker does not trust the link's own `target_in_force()`.
    accepted: Option<Target>,
    /// The last `$GY` reply did not echo `<interval> 6` and only `$SY` frames followed:
    /// the resync may configure the heartbeat.
    gy_mismatch: bool,
    /// The reboot reported a POST failure, or was detected without `$AB` (state unknown):
    /// no `$FS` re-send. Reset when the re-send window ends.
    no_fs_resend: bool,
    /// Last `$GE` answered `$OK` while synced: (generation, flags, index in `sent`).
    last_ge: Option<(u32, u16, usize)>,
    /// Index in `sent` of the last `$FF`.
    last_ff: Option<usize>,
    /// Mirror of the link's line reader over every byte delivered to it: tells the
    /// harness when a reply (or `$AB`) may have closed the command in flight.
    rx_mirror: LineReader,
    /// Emission time of the last frame not closed by a reply or `$AB` yet.
    outstanding_since_ms: Option<u64>,
    /// `$GE` emitted while synced and not answered yet: (generation, index in `sent`).
    pending_ge: Option<(u32, usize)>,
    /// A `ControllerRebooted` was drained and only the target re-send was emitted since.
    resend_window: bool,
    /// The link was synced with a fresh current-generation target when the last bytes
    /// were delivered, i.e. when a reboot in them was detected.
    vouched_at_delivery: bool,
    /// Bound of the post-reboot re-send: 6 A (comms-loss value) unless vouched.
    resend_cap_a: u8,
}

impl Harness {
    pub fn new(cfg: LinkConfig, ctl: FakeController) -> Harness {
        Harness {
            link: Link::new(cfg),
            ctl,
            now: 0,
            sent: Vec::new(),
            events: Vec::new(),
            core: None,
            next_core_ms: 0,
            last_accepted_ms: None,
            accepted: None,
            gy_mismatch: false,
            no_fs_resend: false,
            last_ge: None,
            last_ff: None,
            rx_mirror: LineReader::new(),
            outstanding_since_ms: None,
            pending_ge: None,
            resend_window: false,
            vouched_at_delivery: false,
            resend_cap_a: 6,
            core_fn: None,
            core_ceiling_ma: None,
            accepted_ceiling_ma: None,
        }
    }

    /// Default config, core running at `core`, started and synced at t = 0.
    pub fn started(ctl: FakeController, core: Option<TargetKind>) -> Harness {
        let mut h = Harness::new(LinkConfig::default(), ctl);
        h.core = core;
        h.start();
        h
    }

    pub fn start(&mut self) {
        self.link.handle_tick(self.now);
        self.pump();
    }

    /// Nova reboot: a fresh link, same controller and clock.
    pub fn restart_nova(&mut self) {
        let cfg = *self.link.config();
        self.link = Link::new(cfg);
        self.last_accepted_ms = None;
        self.accepted = None;
        self.accepted_ceiling_ma = None;
        self.outstanding_since_ms = None;
        self.resend_window = false;
        self.gy_mismatch = false;
        self.start();
    }

    pub fn set_target(&mut self, kind: TargetKind) {
        let generation = self.link.snapshot().sync_generation;
        self.set_target_gen(generation, kind);
    }

    pub fn request_feature(
        &mut self,
        feature: Feature,
        enabled: bool,
    ) -> Result<RequestId, Rejected> {
        let r = self.link.request_feature(self.now, feature, enabled);
        self.pump();
        r
    }

    pub fn set_target_gen(&mut self, generation: u32, kind: TargetKind) {
        if self.link.health() == Health::Up && generation == self.link.snapshot().sync_generation {
            self.last_accepted_ms = Some(self.now);
            self.accepted_ceiling_ma = self.core_ceiling_ma;
            // `$SC` refuses < 6 A: the link reads a sub-minimum run as a pause.
            let kind = match kind {
                TargetKind::Run { current_a } if current_a < 6 => TargetKind::Pause,
                kind => kind,
            };
            self.accepted = Some(Target { generation, kind });
        }
        self.link.set_target(self.now, Target { generation, kind });
        self.pump();
    }

    fn has_core(&self) -> bool {
        self.core.is_some() || self.core_fn.is_some()
    }

    fn refresh_core(&mut self) {
        let kind = match self.core_fn.as_mut() {
            Some(f) => {
                let (kind, ceiling_ma) = f(&self.link, self.now);
                self.core_ceiling_ma = Some(ceiling_ma);
                Some(kind)
            }
            None => self.core,
        };
        if let Some(kind) = kind {
            self.next_core_ms = self.now + 1000;
            self.set_target(kind);
        }
    }

    /// Deliver bytes from the controller side (e.g. an `$AB` or `$AT`).
    pub fn inject(&mut self, bytes: &[u8]) {
        self.deliver(bytes);
        self.pump();
    }

    /// Hand received bytes to the link. Only a reply with the sequence id of the last
    /// frame, a bare `$NK` (the controller could not read it) or `$AB` closes the command
    /// in flight; anything else leaves the outstanding window open until the timeout.
    /// A `$GE` answered `$OK` (from the fake or a spoofed line) is recorded for the `$FF`
    /// check, a `$GY` reply for the `$SY <i> 6` check.
    fn deliver(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            let reply = match self.rx_mirror.push(byte).map(decode) {
                Some(Ok(Inbound::Reply(reply))) => reply,
                Some(Ok(Inbound::Event(Event::Boot(boot)))) => {
                    self.outstanding_since_ms = None;
                    self.pending_ge = None;
                    self.gy_mismatch = false;
                    self.no_fs_resend = POST_FAILURE_CODES.contains(&boot.postcode);
                    continue;
                }
                _ => continue,
            };
            let last = self.sent.last();
            let last_seq = last.map(|s| s.seq);
            // Only the first answer closes the frame: a duplicate with the same seq is
            // stale for the link (nothing in flight any more).
            let matched = self.outstanding_since_ms.is_some()
                && reply.seq.is_some_and(|s| Some(s.get()) == last_seq);
            if matched || (reply.seq.is_none() && reply.kind == ReplyKind::Nk) {
                self.outstanding_since_ms = None;
            }
            if matched && last.is_some_and(|s| s.body == "GY") {
                let interval = self.link.config().heartbeat_interval_s;
                self.gy_mismatch = reply.kind == ReplyKind::Ok
                    && rapi::typed::heartbeat(&reply.data)
                        .is_ok_and(|hb| hb.interval_s != u16::from(interval) || hb.fallback_a != 6);
            }
            match (reply.seq.map(|s| s.get()), self.pending_ge) {
                (Some(seq), Some((generation, index))) if Some(seq) == last_seq => {
                    if reply.kind == ReplyKind::Ok {
                        if let Ok(settings) = rapi::typed::settings(&reply.data) {
                            self.last_ge = Some((generation, settings.flags, index));
                        }
                    }
                    self.pending_ge = None;
                }
                // Bare `$NK`: a failed attempt, any later answer is stale.
                (None, _) => self.pending_ge = None,
                _ => {}
            }
        }
        self.vouched_at_delivery = self.vouched();
        self.link.handle_bytes(self.now, bytes);
    }

    /// Synced with a current-generation target accepted less than the TTL ago.
    fn vouched(&self) -> bool {
        let generation = self.link.snapshot().sync_generation;
        self.link.health() == Health::Up
            && self.accepted.is_some_and(|t| t.generation == generation)
            && self.target_fresh()
    }

    /// The last target handed over while it could be accepted is younger than the TTL.
    fn target_fresh(&self) -> bool {
        let ttl_ms = u64::from(self.link.config().target_ttl_ms);
        self.last_accepted_ms.is_some_and(|t| self.now < t + ttl_ms)
    }

    /// Move frames between link and controller until both are quiet, checking every frame.
    /// Events are drained after each exchange so `Logged::sent_before` is exact.
    pub fn pump(&mut self) {
        // A link that keeps the line busy without time passing is a loop (e.g. chasing a
        // clamp): fail instead of hanging.
        for _ in 0..1000 {
            if self.drain_events() {
                self.refresh_core();
            }
            let Some(frame) = self.link.poll_transmit() else {
                return;
            };
            let (body, seq) = parse_frame(frame.as_bytes());
            self.check_invariants(&body);
            self.outstanding_since_ms = Some(self.now);
            if !matches!(body.split(' ').next(), Some("SC" | "FS")) {
                self.resend_window = false;
                self.no_fs_resend = false;
            }
            if body != "GY" && !(body.starts_with("SY ") && body.split(' ').count() == 3) {
                self.gy_mismatch = false;
            }
            let index = self.sent.len();
            let synced = self.link.health() == Health::Up;
            if body.starts_with("FF") {
                self.last_ff = Some(index);
            }
            self.pending_ge =
                (synced && body == "GE").then(|| (self.link.snapshot().sync_generation, index));
            self.sent.push(Sent {
                at_ms: self.now,
                body,
                seq,
            });
            let answer = self.ctl.on_frame(self.now, frame.as_bytes());
            if !answer.is_empty() {
                self.deliver(&answer);
            }
        }
        panic!("more than 1000 frames at t = {} ms", self.now);
    }

    /// Returns true if a `Synced` event was drained.
    fn drain_events(&mut self) -> bool {
        let mut synced = false;
        while let Some(event) = self.link.poll_event() {
            synced |= matches!(event, LinkEvent::Synced { .. });
            match event {
                LinkEvent::ControllerRebooted { lost_notice } => {
                    self.resend_window = true;
                    if lost_notice {
                        self.no_fs_resend = true;
                    }
                    self.resend_cap_a = if self.vouched_at_delivery { u8::MAX } else { 6 };
                }
                // While down only the `$GV` probe may be sent.
                LinkEvent::Down => self.resend_window = false,
                _ => {}
            }
            self.events.push(Logged {
                at_ms: self.now,
                sent_before: self.sent.len(),
                event,
            });
        }
        synced
    }

    /// Advance the virtual clock by `ms`, waking at every link deadline and core refresh.
    pub fn advance(&mut self, ms: u64) {
        let end = self.now + ms;
        for _ in 0..1_000_000 {
            let mut next = end;
            if let Some(d) = self.link.next_deadline_ms() {
                next = next.min(d);
            }
            if self.has_core() {
                next = next.min(self.next_core_ms);
            }
            next = next.max(self.now + 1).min(end);
            self.now = next;
            self.ctl.tick(self.now);
            self.link.handle_tick(self.now);
            self.pump();
            if self.has_core() && self.now >= self.next_core_ms {
                self.refresh_core();
            }
            if self.now >= end {
                return;
            }
        }
        panic!("advance did not reach {end}");
    }

    /// Advance in 10 ms steps until `cond` holds; panics after `max_ms`.
    pub fn advance_until(&mut self, max_ms: u64, mut cond: impl FnMut(&Harness) -> bool) {
        let end = self.now + max_ms;
        while !cond(self) {
            assert!(self.now < end, "condition not met within {max_ms} ms");
            self.advance(10);
        }
    }

    pub fn bodies(&self) -> Vec<&str> {
        self.sent.iter().map(|s| s.body.as_str()).collect()
    }

    pub fn bodies_from(&self, index: usize) -> Vec<&str> {
        self.sent[index..].iter().map(|s| s.body.as_str()).collect()
    }

    pub fn has_event(&self, event: LinkEvent) -> bool {
        self.events.iter().any(|e| e.event == event)
    }

    pub fn event_index(&self, event: LinkEvent) -> Option<usize> {
        self.events.iter().position(|e| e.event == event)
    }

    /// Safety invariants of spec `rapi-link` checked on every emitted frame, against the
    /// link state at the moment the frame was produced and the target the harness handed
    /// in (never the link's own idea of its target).
    fn check_invariants(&self, body: &str) {
        let tokens: Vec<&str> = body.split(' ').collect();
        let link = &self.link;
        // One command in flight: a new frame only after a matching reply, a bare `$NK`,
        // `$AB` or the timeout.
        if let Some(since) = self.outstanding_since_ms {
            assert!(
                self.now >= since + u64::from(link.config().reply_timeout_ms),
                "{body} at {} while the frame sent at {since} is still in flight",
                self.now
            );
        }
        let health = link.health();
        let up = health == Health::Up;
        let generation = link.snapshot().sync_generation;
        let target = self.accepted;
        let current_gen = target.filter(|t| t.generation == generation);
        let fresh = self.target_fresh();
        let interval = link.config().heartbeat_interval_s.to_string();
        let state = link.snapshot().state.map(|s| s.value);
        let in_fault = state.is_some_and(|s| matches!(s, 0x04..=0x0B | 0x0E..=0x11));
        let name = tokens[0];
        if matches!(name, "FS" | "FE") {
            // `$FS` turns a fault (a POST failure included) into sleeping: a fault clear.
            assert!(
                !in_fault,
                "{body} while the controller is in fault {state:?}"
            );
            assert!(
                up || !self.no_fs_resend,
                "{body} re-sent after a POST-failure $AB or a lost reboot"
            );
        }
        assert!(
            !matches!(name, "FD" | "FC" | "Z0" | "SK"),
            "forbidden frame {body}"
        );
        match name {
            "FF" => {
                assert_eq!(tokens.len(), 3, "FF form: {body}");
                let (bit, inverted, safety) = ff_letter(tokens[1]).expect("FF letter");
                let enabled = match tokens[2] {
                    "1" => true,
                    "0" => false,
                    _ => panic!("FF value: {body}"),
                };
                assert!(enabled || !safety, "persistent safety disable: {body}");
                assert!(up, "{body} while not synced");
                // EEPROM write only on a real change seen by a `$GE` of this generation,
                // read after the previous `$FF` (no blind retry).
                let (ge_gen, flags, ge_index) = self.last_ge.expect("FF without a GE read");
                assert_eq!(
                    ge_gen, generation,
                    "{body} after a GE of another generation"
                );
                assert!(
                    self.last_ff.is_none_or(|ff| ge_index > ff),
                    "{body} without a GE read since the previous FF"
                );
                let shown = (flags & bit != 0) != inverted;
                assert_ne!(shown, enabled, "{body} for a feature already in that state");
            }
            "SY" => match tokens.len() {
                1 => {
                    assert!(up, "pulse while not synced");
                    assert!(current_gen.is_some(), "pulse without current target");
                    assert!(fresh, "pulse with a stale target at {}", self.now);
                }
                3 => {
                    assert_eq!(tokens[1], interval, "SY interval: {body}");
                    assert_eq!(tokens[2], "6", "SY fallback: {body}");
                    // `$SY <i> 6` resets the controller timer like a pulse (design D7).
                    if up {
                        assert!(
                            current_gen.is_some() && fresh,
                            "{body} while synced without a fresh current target"
                        );
                    } else {
                        assert!(
                            self.gy_mismatch,
                            "{body} in resync without a GY configuration mismatch"
                        );
                    }
                }
                _ => panic!("forbidden SY form: {body}"),
            },
            "SC" => {
                assert!(
                    tokens.len() == 3 && tokens[2] == "V",
                    "non-volatile SC: {body}"
                );
                let n: u8 = tokens[1].parse().unwrap();
                let run_a = match target.map(|t| t.kind) {
                    Some(TargetKind::Run { current_a }) => Some(current_a),
                    _ => None,
                };
                if up {
                    if let Some(ceiling_ma) = self.core_ceiling_ma {
                        assert!(
                            u32::from(n) * 1000 <= ceiling_ma,
                            "{body} above the core ceiling {ceiling_ma} mA"
                        );
                    }
                    assert!(current_gen.is_some(), "{body} from another generation");
                    let current_a = run_a.unwrap_or_else(|| panic!("{body} with {target:?}"));
                    assert!(n <= current_a, "{body} above target {current_a}");
                    if !fresh {
                        // A stale target never raises the current: the controller may be
                        // at its 6 A heartbeat fallback by the time any `$SC` lands, so
                        // the comms-loss value is the bound, whatever the link observed.
                        assert!(
                            n <= 6,
                            "{body} with a stale target at {}, controller at {} A",
                            self.now,
                            self.ctl.capacity_a
                        );
                    }
                } else {
                    assert!(self.resend_window, "{body} while not synced, not a re-send");
                    match run_a {
                        Some(current_a) => {
                            assert!(n <= current_a, "{body} above target {current_a}");
                            if let Some(ceiling_ma) = self.accepted_ceiling_ma {
                                assert!(
                                    u32::from(n) * 1000 <= ceiling_ma,
                                    "{body} above the core ceiling {ceiling_ma} mA"
                                );
                            }
                            // Re-send after a reboot detected while not synced or with a
                            // stale target: the comms-loss value at most (design D8).
                            assert!(
                                n <= self.resend_cap_a,
                                "{body} re-sent above {} A",
                                self.resend_cap_a
                            );
                        }
                        // No run target (none yet, or a pause `$FS` cannot apply): the
                        // comms-loss value only.
                        None => assert!(n <= 6, "{body} re-sent with {target:?}"),
                    }
                }
            }
            "FS" => {
                assert_eq!(
                    target.map(|t| t.kind),
                    Some(TargetKind::Pause),
                    "FS: {target:?}"
                );
                if up {
                    assert!(current_gen.is_some(), "FS from another generation");
                } else {
                    assert!(self.resend_window, "FS while not synced, not a re-send");
                }
            }
            "FE" | "SB" => {
                assert!(up, "{body} while not synced");
                assert!(
                    matches!(current_gen.map(|t| t.kind), Some(TargetKind::Run { .. })),
                    "{body} with target {target:?}"
                );
                if name == "FE" {
                    assert!(fresh, "FE with a stale target at {}", self.now);
                }
            }
            _ => {}
        }
    }
}
