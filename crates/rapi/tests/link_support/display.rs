//! The display (change `m4-controller-display`): what the fake controller shows, and the rules of
//! every display command (delta `rapi-link`), judged from the bytes delivered to the link and the
//! frames it sent, never from what the link concluded.
use rapi::link::{Health, Link, Screen, ScreenText};
use rapi::{decode, Event, Inbound, LineReader, ReplyKind};
// For the unit tests of `rapi`, a `no_std` crate.
use std::{
    boxed::Box,
    format,
    string::{String, ToString},
    vec::Vec,
};

use super::{Override, Sent};

const VFLAG_IN_MENU: u16 = 0x0800;
const REPLY_TIMEOUT_MS: u64 = 2000;

/// The controller's own text and colour.
const OWN_LINE: [u8; 16] = *b"own text        ";
const OWN_COLOUR: u8 = 2;

pub fn is_display_command(name: &str) -> bool {
    matches!(name, "F0" | "FP" | "FB")
}

pub fn is_fault(state: u8) -> bool {
    matches!(state, 0x04..=0x11)
}

/// Pseudo-random, the same for a seed.
fn next_random(seed: &mut u64) -> u64 {
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *seed >> 33
}

/// The display of the fake controller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeDisplay {
    pub by_controller: bool,
    pub lines: [[u8; 16]; 2],
    pub colour: u8,
    /// Half of the display commands are refused, or lose their answer: the seed.
    pub failures: Option<u64>,
}

impl Default for FakeDisplay {
    fn default() -> FakeDisplay {
        FakeDisplay {
            by_controller: true,
            lines: [OWN_LINE; 2],
            colour: OWN_COLOUR,
            failures: None,
        }
    }
}

impl FakeDisplay {
    /// The controller draws its own text, at a boot, a fault, or the end of a menu.
    pub fn draw(&mut self) {
        self.lines = [OWN_LINE; 2];
        self.colour = OWN_COLOUR;
    }

    pub fn text(&self) -> [String; 2] {
        self.lines
            .map(|line| String::from_utf8_lossy(&line).to_string())
    }

    pub(super) fn failure(&mut self, name: &str) -> Option<Override> {
        let seed = self
            .failures
            .as_mut()
            .filter(|_| is_display_command(name))?;
        match next_random(seed) % 10 {
            0 | 1 => Some(Override::Nk("")),
            2 => Some(Override::BareNak),
            3 => Some(Override::Mute),
            4 => Some(Override::ReplyLost),
            _ => None,
        }
    }

    /// `None`: not a display command.
    pub(super) fn execute(&mut self, tokens: &[&str], in_fault: bool) -> Option<bool> {
        match tokens {
            ["F0", writer] => {
                self.by_controller = *writer != "0";
                if self.by_controller {
                    self.draw();
                }
                Some(true)
            }
            // A run of spaces makes empty words, each put back as one space.
            ["FP", column, line, text @ ..] if !text.is_empty() => {
                if in_fault {
                    return Some(false);
                }
                let line = &mut self.lines[line.parse::<usize>().unwrap()];
                let cells = line.iter_mut().skip(column.parse().unwrap());
                for (cell, c) in cells.zip(text.join(" ").bytes()) {
                    *cell = c;
                }
                Some(true)
            }
            ["FB", colour] => {
                self.colour = colour.parse().unwrap();
                Some(true)
            }
            _ => None,
        }
    }
}

/// The screen wanted, asked for before every frame.
pub type ScreenFn = Box<dyn FnMut(u64) -> Screen>;

/// Another text on every turn, both lines and the colour, with runs of spaces of any length.
pub fn changing_screen(mut seed: u64) -> ScreenFn {
    Box::new(move |_| {
        let mut line = || {
            let cells = (0..16).map(|_| match next_random(&mut seed) % 40 {
                n @ 0..26 => char::from(b'A' + n as u8),
                26 => ':',
                _ => ' ',
            });
            cells.collect::<String>()
        };
        let lines = [line(), line()];
        let colour = (next_random(&mut seed) % 8) as u8;
        Screen::Nova(ScreenText::new([&lines[0], &lines[1]], colour))
    })
}

/// Any level: mostly a text of Nova's, sometimes the controller's, held for a while or changing on
/// every turn.
pub fn any_screen(mut seed: u64) -> ScreenFn {
    let mut texts = changing_screen(next_random(&mut seed));
    let mut held = Screen::Controller;
    let mut until_ms = 0;
    Box::new(move |now| {
        if now >= until_ms {
            held = match next_random(&mut seed) % 5 {
                0 => Screen::Controller,
                _ => texts(now),
            };
            // One time in three, the next turn has another one.
            if !next_random(&mut seed).is_multiple_of(3) {
                until_ms = now.saturating_add(next_random(&mut seed) % 20_000);
            }
        }
        held
    })
}

struct InFlight {
    body: String,
    seq: u8,
    sent_ms: u64,
    /// Of the link, not of the console.
    link: bool,
}

/// The rules, and the display frames.
#[derive(Default)]
pub struct DisplayWatch {
    pub screen: Option<ScreenFn>,
    pub sent: Vec<Sent>,
    /// The answer to the next display command reaches the link this much later.
    pub delay_next_reply_ms: Option<u64>,
    rx: LineReader,
    in_flight: Option<InFlight>,
    /// The last frame is a display command.
    pub is_last: bool,
    vflags: u16,
    state: Option<u8>,
    version: Option<(u8, u8)>,
    /// When the last display command of this run left, and when it failed.
    last_ms: Option<u64>,
    failed_ms: Option<(u64, String)>,
    generation: u32,
    /// The last `$F0` of this sync: whether it gives the display back, and is acknowledged.
    writer: Option<(bool, bool)>,
}

impl DisplayWatch {
    pub fn new(screen: Option<ScreenFn>) -> DisplayWatch {
        DisplayWatch {
            screen,
            ..DisplayWatch::default()
        }
    }

    /// A new run of Nova. The frames and the screen stay.
    pub fn restart(&mut self) {
        *self = DisplayWatch {
            screen: self.screen.take(),
            sent: core::mem::take(&mut self.sent),
            ..DisplayWatch::default()
        };
    }

    /// Hands the screen of this turn to `set`.
    pub fn hand_over(&mut self, now: u64, set: impl FnOnce(Screen)) {
        if let Some(screen) = self.screen.as_mut() {
            set(screen(now));
        }
    }

    pub fn bodies(&self) -> Vec<&str> {
        self.sent.iter().map(|s| s.body.as_str()).collect()
    }

    /// The exchange of a display command ended with bytes that were nothing but its answer.
    pub fn is_quiet(&self, chunks: &[Vec<u8>]) -> bool {
        let lines = chunks.concat().iter().filter(|b| **b == b'\r').count();
        lines == 1 && self.in_flight.is_none()
    }

    /// `Some` for a display command of the link, checked and noted.
    pub fn frame_sent(
        &mut self,
        now: u64,
        frame: &[u8],
        (body, seq): (&str, u8),
        link: &Link,
        console: bool,
    ) -> bool {
        let is_display = !console && is_display_command(body.split(' ').next().unwrap_or(""));
        self.expire(now);
        let generation = link.snapshot().sync_generation;
        if core::mem::replace(&mut self.generation, generation) != generation {
            self.writer = None;
        }
        if is_display {
            self.check(now, frame, body, link);
            self.last_ms = Some(now);
            if let Some(writer) = body.strip_prefix("F0 ") {
                self.writer = Some((writer == "1", false));
            }
            self.sent.push(Sent {
                at_ms: now,
                body: body.to_string(),
                seq,
            });
        }
        self.is_last = is_display;
        self.in_flight = Some(InFlight {
            body: body.to_string(),
            seq,
            sent_ms: now,
            link: !console,
        });
        is_display
    }

    /// The version last read is known, and 8.2 or later.
    pub fn may_be_taken(&self) -> bool {
        self.version.is_some_and(|v| v >= (8, 2))
    }

    fn expire(&mut self, now: u64) {
        let over = |f: &mut InFlight| now >= f.sent_ms.saturating_add(REPLY_TIMEOUT_MS);
        if let Some(f) = self.in_flight.take_if(over) {
            self.failed(f.sent_ms + REPLY_TIMEOUT_MS, f);
        }
    }

    fn failed(&mut self, at_ms: u64, f: InFlight) {
        if f.link && is_display_command(&f.body[..2]) {
            self.failed_ms = Some((at_ms, f.body));
        }
    }

    fn check(&self, now: u64, frame: &[u8], body: &str, link: &Link) {
        let what = format!("{body} at {now}");
        assert_eq!(link.health(), Health::Up, "{what} outside a sync");
        assert!(self.in_flight.is_none(), "{what} with a command in flight");
        // 31 without the CR.
        assert!(frame.len() <= 32, "{what}: {} bytes", frame.len());
        // The sequence number is a word too.
        assert!(body.split(' ').count() < 10, "{what}: too many words");
        assert_eq!(self.vflags & VFLAG_IN_MENU, 0, "{what} over a menu");
        let gives_back = body == "F0 1";
        let in_fault = self.state.is_some_and(is_fault);
        assert!(gives_back || !in_fault, "{what} in a fault");
        assert!(
            gives_back || self.may_be_taken(),
            "{what} to a controller of version {:?}",
            self.version
        );
        assert!(
            body.starts_with("F0") || self.writer.is_some_and(|(controller, _)| !controller),
            "{what} on a display that Nova did not take"
        );
        assert!(
            !gives_back || self.writer != Some((true, true)),
            "{what} on a display already given back"
        );
        assert!(
            self.last_ms.is_none_or(|t| now >= t + 250),
            "{what} too soon"
        );
        if let Some((at_ms, failed)) = &self.failed_ms {
            let silence_ms = match (gives_back && in_fault, failed == "F0 1") {
                (true, true) => 2000,
                (true, false) => 0,
                (false, _) => 10_000,
            };
            assert!(
                now >= at_ms.saturating_add(silence_ms),
                "{what}, {failed} failed at {at_ms}"
            );
        }
    }

    /// The bytes given to the link, before it reads them.
    pub fn delivered(&mut self, now: u64, bytes: &[u8]) {
        self.expire(now);
        for &byte in bytes {
            match self.rx.push(byte).map(decode) {
                Some(Ok(Inbound::Event(Event::State(at)))) => {
                    self.reading(at.state, at.vflags);
                }
                Some(Ok(Inbound::Event(Event::Boot(_)))) => {
                    self.in_flight = None;
                }
                Some(Ok(Inbound::Reply(reply))) => {
                    let ours = |f: &mut InFlight| reply.seq.is_none_or(|s| s.get() == f.seq);
                    if reply.seq.is_none() && reply.kind == ReplyKind::Ok {
                        continue;
                    }
                    let Some(f) = self.in_flight.take_if(ours) else {
                        continue;
                    };
                    if reply.kind == ReplyKind::Nk {
                        self.failed(now, f);
                    } else if f.link {
                        self.answered(&f.body, &reply.data);
                    }
                }
                _ => {}
            }
        }
    }

    fn answered(&mut self, body: &str, data: &str) {
        match body {
            "GS" => {
                if let Ok(status) = rapi::typed::status(data) {
                    self.reading(status.state, status.vflags);
                }
            }
            "GV" => self.version = version(data),
            "F0 1" => {
                if let Some((true, acknowledged)) = self.writer.as_mut() {
                    *acknowledged = true;
                }
            }
            _ => {}
        }
    }

    fn reading(&mut self, state: u8, vflags: u16) {
        self.state = Some(state);
        self.vflags = vflags;
    }
}

/// Major and minor, of `9.0.0.core 5.2.1` and the like.
fn version(data: &str) -> Option<(u8, u8)> {
    let name = data.split(' ').next()?;
    let mut parts = name.split('.');
    let major = parts.next()?;
    // `D9.0.0.legacy` is known, `D8.2.0` is not (design F18).
    let known = major.strip_prefix('D').filter(|m| *m != "8");
    let major = known.unwrap_or(major).parse().ok()?;
    Some((major, parts.next()?.parse().ok()?))
}
