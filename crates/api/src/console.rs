//! The debug console's host side (change `m1-debug-console`, design D2, D3, D4): the log ring,
//! the reader that fills a console message into a session buffer, the installer toggle's state
//! and the answers of the two installer routes. No I/O, no allocator.
//!
//! **Ring** ([`LogRing`]). A byte ring of whole `\n`-terminated lines. `head` counts the bytes
//! ever written (it wraps at 4 GiB), `tail` is the stream position of the oldest whole line
//! held. A line that does not fit pushes `tail` past whole lines (drop-oldest); the writer never
//! waits for a reader. Every byte of a record outside `0x20..=0x7E` is stored as `\xhh`, so one
//! record is one printable line and no logged value can fake a `rapi:` frame line. A stored line
//! is at most [`CONSOLE_LINE_MAX`] bytes with its `\n`.
//!
//! **Reader** ([`render_message`]). The stream session renders a console message into its own
//! buffer: whole lines from the cursor, pieces of at most [`PIECE`] bytes, each copied under one
//! short [`ConsoleSource::with_ring`] call (the firmware's critical section), re-checking after
//! every piece that the writer did not overtake the read position. There is no `more` field and
//! no reader heap: while lines remain past the cursor, the session sends the next message at
//! least [`CONSOLE_MIN_INTERVAL_MS`] later.
//!
//! **Positions.** A cursor is a stream position. A message's `next` is always on a line
//! boundary, and stays valid for as long as it is at or after `tail`.

use core::fmt::{self, Write as _};

use rapi::link::{ConsoleEffect, ConsoleOutcome, ConsoleRefused, ConsoleResult};
use rapi::{ConsoleCommand, ConsoleHint, ConsoleRefusal};
use serde::Serialize;

use crate::error::ApiError;
use crate::render::{self, BufferFull, Reply};
use crate::ws::FRAME_BUF;

/// Bytes of the firmware's ring (design D3).
pub const RING_BYTES: usize = 4096;
/// A stored line, its `\n` included (design D3).
pub const CONSOLE_LINE_MAX: usize = 960;
/// The console message without its text: `{"type":"console",...,"text":"` and the closing `"}`.
pub const ENVELOPE_MAX: usize = 140;
/// Escaped text per message (F-I8), a bound of the contract: it does not grow with [`FRAME_BUF`].
pub const TEXT_MAX: usize = 1988;
/// JSON escaping of a printable-ASCII line at most doubles it; one line always fits a message,
/// and a message always fits a frame.
const _: () = assert!(2 * CONSOLE_LINE_MAX <= TEXT_MAX);
const _: () = assert!(TEXT_MAX + ENVELOPE_MAX <= FRAME_BUF);
/// The reader copies at most this many bytes per critical section.
pub const PIECE: usize = 256;
/// A session is sent at most one console message per this time.
pub const CONSOLE_MIN_INTERVAL_MS: u64 = 500;

/// The firmware's ring type.
pub type Ring = LogRing<RING_BYTES>;

/// Where a position stands in the ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    /// First position to read (a line boundary).
    pub pos: u32,
    /// Bytes lost between the cursor and `pos` (`tail - cursor`).
    pub dropped: u32,
    /// The history restarted for this client: no cursor, another boot, or a cursor outside the
    /// ring.
    pub restarted: bool,
}

/// What [`LogRing::copy_from`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// This many bytes were copied (`0` at the head).
    Copied(usize),
    /// The writer dropped the position: the oldest line now starts at `tail`.
    Overtaken { tail: u32 },
}

/// A byte ring of whole printable lines.
pub struct LogRing<const N: usize> {
    buf: [u8; N],
    /// Bytes ever written, modulo 2^32.
    head: u32,
    /// Stream position of the oldest line.
    tail: u32,
    /// Index in `buf` of `tail`.
    tail_idx: usize,
    /// Bytes held (`head - tail`).
    len: usize,
}

const fn printable(b: u8) -> bool {
    matches!(b, 0x20..=0x7E)
}

const HEX: &[u8; 16] = b"0123456789abcdef";

impl<const N: usize> LogRing<N> {
    pub const fn new() -> Self {
        const { assert!(N >= 2, "a ring holds at least one byte and a newline") };
        Self {
            buf: [0; N],
            head: 0,
            tail: 0,
            tail_idx: 0,
            len: 0,
        }
    }

    /// An empty ring whose stream positions start at `head` (the firmware starts at 0; tests
    /// start near `u32::MAX` to cross the wrap at 4 GiB).
    pub const fn starting_at(head: u32) -> Self {
        let mut ring = Self::new();
        ring.head = head;
        ring.tail = head;
        ring
    }

    /// Bytes ever written, modulo 2^32.
    pub const fn head(&self) -> u32 {
        self.head
    }

    /// Stream position of the oldest line held.
    pub const fn tail(&self) -> u32 {
        self.tail
    }

    /// Bytes held.
    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    const fn max_line() -> usize {
        if CONSOLE_LINE_MAX < N {
            CONSOLE_LINE_MAX
        } else {
            N
        }
    }

    /// Appends one record as one line: bytes outside `0x20..=0x7E` as `\xhh`, cut to
    /// `CONSOLE_LINE_MAX - 1` stored bytes (never inside an escape), then `\n`. Older whole
    /// lines are dropped to make room.
    pub fn write_line(&mut self, record: &[u8]) {
        let limit = Self::max_line() - 1;
        let mut stored = 0;
        for &b in record {
            let unit = if printable(b) { 1 } else { 4 };
            if stored + unit > limit {
                break;
            }
            stored += unit;
        }
        while N - self.len < stored + 1 {
            self.drop_oldest_line();
        }
        let mut written = 0;
        for &b in record {
            if written == stored {
                break;
            }
            if printable(b) {
                self.push(b);
                written += 1;
            } else {
                for e in [
                    b'\\',
                    b'x',
                    HEX[usize::from(b >> 4)],
                    HEX[usize::from(b & 15)],
                ] {
                    self.push(e);
                }
                written += 4;
            }
        }
        self.push(b'\n');
    }

    fn push(&mut self, b: u8) {
        self.buf[(self.tail_idx + self.len) % N] = b;
        self.len += 1;
        self.head = self.head.wrapping_add(1);
    }

    fn drop_oldest_line(&mut self) {
        let mut line = self.len;
        for i in 0..self.len {
            if self.buf[(self.tail_idx + i) % N] == b'\n' {
                line = i + 1;
                break;
            }
        }
        self.tail = self.tail.wrapping_add(line as u32);
        self.tail_idx = (self.tail_idx + line) % N;
        self.len -= line;
    }

    /// Whether `pos` is a position the ring still holds (`tail ..= head`).
    fn holds(&self, pos: u32) -> bool {
        pos.wrapping_sub(self.tail) as usize <= self.len
    }

    fn at(&self, pos: u32) -> u8 {
        self.buf[(self.tail_idx + pos.wrapping_sub(self.tail) as usize) % N]
    }

    /// Where a subscription starts reading (design D3 "Cursor"). `after: None` is a
    /// subscription without a cursor; `same_boot` is false for another boot identifier.
    pub fn resolve(&self, after: Option<u32>, same_boot: bool) -> Start {
        let oldest = Start {
            pos: self.tail,
            dropped: 0,
            restarted: true,
        };
        let (Some(c), true) = (after, same_boot) else {
            return oldest;
        };
        if self.holds(c) {
            // A cursor is always a line boundary; a client that made one up reads as restarted.
            let boundary = c == self.tail || c == self.head || self.at(c.wrapping_sub(1)) == b'\n';
            return if boundary {
                Start {
                    pos: c,
                    dropped: 0,
                    restarted: false,
                }
            } else {
                oldest
            };
        }
        // Before the window and the window does not wrap: lines were lost. Beyond `head`, or a
        // wrapped window (an accepted glitch every 4 GiB): the history restarted.
        if self.tail <= self.head && c < self.tail {
            Start {
                pos: self.tail,
                dropped: self.tail - c,
                restarted: false,
            }
        } else {
            oldest
        }
    }

    /// Copies up to `out.len()` bytes from `pos` to the head. `pos` must be a position the
    /// caller has read up to; it is [`Piece::Overtaken`] when the writer has dropped it since.
    pub fn copy_from(&self, pos: u32, out: &mut [u8]) -> Piece {
        if !self.holds(pos) {
            return Piece::Overtaken { tail: self.tail };
        }
        let available = self.len - pos.wrapping_sub(self.tail) as usize;
        let n = available.min(out.len());
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = self.at(pos.wrapping_add(i as u32));
        }
        Piece::Copied(n)
    }
}

impl<const N: usize> Default for LogRing<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// What the session's console step needs from the firmware: the boot identifier, the toggle and
/// the ring behind its lock. Two implementations: the firmware's (a static ring in a critical
/// section) and the host tests'.
pub trait ConsoleSource {
    /// The identifier of this boot, drawn once at start; it only tells boots apart.
    fn boot_id(&self) -> u32;
    /// The `rapi_console` option as of now.
    fn rapi_console(&self) -> bool;
    /// Runs `f` on the ring in one short critical section (a few microseconds: `f` copies at
    /// most [`PIECE`] bytes).
    fn with_ring<R>(&self, f: impl FnOnce(&Ring) -> R) -> R;
}

/// Where a session reads next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    /// From the oldest line held, reported as a restart.
    Oldest,
    /// After a cursor and boot identifier of an earlier message.
    After { after: u32, boot: u32 },
    /// After the session's own last message.
    Next(u32),
}

/// A rendered console message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rendered {
    /// Bytes of the frame, at the start of the buffer.
    pub len: usize,
    /// The cursor to continue from.
    pub next: u32,
}

/// Room before the text for everything but the closing `"}`.
const PREFIX_RESERVE: usize = ENVELOPE_MAX - 2;

/// Writes into a slice, failing instead of growing.
struct SliceWriter<'a> {
    out: &'a mut [u8],
    len: usize,
}

impl fmt::Write for SliceWriter<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len + s.len();
        self.out
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// Renders one console message into `buf` (at least [`FRAME_BUF`]): the whole lines after
/// `cursor`, up to [`TEXT_MAX`] escaped bytes, or `None` when the ring holds none past it. A
/// refusal to render changes nothing: the caller keeps its cursor and calls again.
pub fn render_message<S: ConsoleSource>(
    source: &S,
    cursor: Cursor,
    buf: &mut [u8],
) -> Result<Option<Rendered>, BufferFull> {
    if buf.len() < FRAME_BUF {
        return Err(BufferFull);
    }
    let boot = source.boot_id();
    let Start {
        pos: start,
        dropped,
        restarted,
    } = source.with_ring(|ring| match cursor {
        Cursor::Oldest => ring.resolve(None, true),
        Cursor::After { after, boot: b } => ring.resolve(Some(after), b == boot),
        Cursor::Next(next) => ring.resolve(Some(next), true),
    });
    let mut dropped = dropped;
    let mut pos = start;
    // Escaped text is built at `buf[PREFIX_RESERVE..]`, the envelope in front of it afterwards.
    let mut out = 0;
    let mut committed_out = 0;
    let mut committed_pos = start;
    let mut piece = [0u8; PIECE];
    'read: loop {
        match source.with_ring(|ring| ring.copy_from(pos, &mut piece)) {
            Piece::Overtaken { tail } => {
                if committed_out > 0 {
                    // Send what is whole; the gap is reported by the next message.
                    break;
                }
                dropped = dropped.saturating_add(tail.wrapping_sub(committed_pos));
                pos = tail;
                committed_pos = tail;
                out = 0;
            }
            Piece::Copied(0) => break,
            Piece::Copied(n) => {
                for &b in &piece[..n] {
                    // The ring holds printable ASCII and `\n`; anything else cannot be here.
                    let b = if printable(b) || b == b'\n' { b } else { b'?' };
                    let width = if matches!(b, b'"' | b'\\' | b'\n') {
                        2
                    } else {
                        1
                    };
                    if out + width > TEXT_MAX {
                        break 'read;
                    }
                    let at = PREFIX_RESERVE + out;
                    match b {
                        b'"' => buf[at..at + 2].copy_from_slice(b"\\\""),
                        b'\\' => buf[at..at + 2].copy_from_slice(b"\\\\"),
                        b'\n' => buf[at..at + 2].copy_from_slice(b"\\n"),
                        _ => buf[at] = b,
                    }
                    out += width;
                    pos = pos.wrapping_add(1);
                    if b == b'\n' {
                        committed_out = out;
                        committed_pos = pos;
                    }
                }
                if n < PIECE {
                    break;
                }
            }
        }
    }
    if committed_out == 0 {
        return Ok(None);
    }
    let mut prefix = [0u8; PREFIX_RESERVE];
    let mut w = SliceWriter {
        out: &mut prefix,
        len: 0,
    };
    write!(
        w,
        "{{\"type\":\"console\",\"boot\":\"{boot:08x}\",\"next\":{committed_pos},\"dropped\":{dropped},\
         \"restarted\":{restarted},\"rapi_console\":{},\"text\":\"",
        source.rapi_console()
    )
    .map_err(|_| BufferFull)?;
    let prefix_len = w.len;
    let end = PREFIX_RESERVE + committed_out;
    buf[end..end + 2].copy_from_slice(b"\"}");
    buf[PREFIX_RESERVE - prefix_len..PREFIX_RESERVE].copy_from_slice(&prefix[..prefix_len]);
    buf.copy_within(PREFIX_RESERVE - prefix_len..end + 2, 0);
    Ok(Some(Rendered {
        len: prefix_len + committed_out + 2,
        next: committed_pos,
    }))
}

/// Why `rapi_console` changed (design D4); the firmware logs it as `console: rapi_console
/// on|off (<cause>)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleCause {
    /// An installer set it.
    Installer,
    /// Logout, expiry or revocation of the last live session.
    LastSessionEnded,
    /// The PIN changed.
    PinChange,
    /// A factory reset was accepted.
    FactoryReset,
}

impl ConsoleCause {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Installer => "installer",
            Self::LastSessionEnded => "last session ended",
            Self::PinChange => "pin change",
            Self::FactoryReset => "factory reset",
        }
    }
}

/// One change of `rapi_console`, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConsoleChange {
    pub on: bool,
    pub cause: ConsoleCause,
}

/// Changes waiting to be logged; the firmware drains them every turn.
const CHANGES_MAX: usize = 4;

/// The runtime-only `rapi_console` option and the changes not logged yet. Never stored: a new
/// one is off.
#[derive(Debug, Default)]
pub struct RapiConsole {
    on: bool,
    changes: heapless::Deque<ConsoleChange, CHANGES_MAX>,
}

impl RapiConsole {
    pub const fn new() -> Self {
        Self {
            on: false,
            changes: heapless::Deque::new(),
        }
    }

    pub const fn is_on(&self) -> bool {
        self.on
    }

    /// Sets the option; a change is queued for the log (the oldest is dropped if the firmware
    /// stopped draining). Returns whether it changed.
    pub fn set(&mut self, on: bool, cause: ConsoleCause) -> bool {
        if self.on == on {
            return false;
        }
        self.on = on;
        if self.changes.is_full() {
            self.changes.pop_front();
        }
        // Cannot fail: a slot was just freed.
        let _ = self.changes.push_back(ConsoleChange { on, cause });
        true
    }

    pub fn take_change(&mut self) -> Option<ConsoleChange> {
        self.changes.pop_front()
    }
}

/// Why a console command is refused, with its class: parse reasons and `above_installer_max`
/// are 422, state reasons 409 (design D4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Invalid,
    Forbidden(Option<ConsoleHint>),
    Managed,
    Unmanaged,
    Unsupported,
    AboveInstallerMax,
    Fault,
    Charging,
    Stale,
    CapacityMismatch,
    TooSoon {
        retry_after_s: u32,
    },
    /// `$FE`, `$FD` or `$FR` during a firmware update hold (`m2-ota-not-while-charging` D2).
    FirmwareUpdate,
    /// `$FE` while a badge is required (`m4-rfid`).
    Rfid,
}

impl Refusal {
    pub const fn status(self) -> u16 {
        match self {
            Self::Invalid
            | Self::Forbidden(_)
            | Self::Managed
            | Self::Unmanaged
            | Self::Unsupported
            | Self::AboveInstallerMax => 422,
            Self::Fault
            | Self::Charging
            | Self::Stale
            | Self::CapacityMismatch
            | Self::TooSoon { .. }
            | Self::FirmwareUpdate
            | Self::Rfid => 409,
        }
    }

    pub const fn reason(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::Forbidden(_) => "forbidden",
            Self::Managed => "managed",
            Self::Unmanaged => "unmanaged",
            Self::Unsupported => "unsupported",
            Self::AboveInstallerMax => "above_installer_max",
            Self::Fault => "fault",
            Self::Charging => "charging",
            Self::Stale => "stale",
            Self::CapacityMismatch => "capacity_mismatch",
            Self::TooSoon { .. } => "too_soon",
            Self::FirmwareUpdate => "firmware_update",
            Self::Rfid => "rfid",
        }
    }
}

impl From<ConsoleRefusal> for Refusal {
    fn from(r: ConsoleRefusal) -> Self {
        match r {
            ConsoleRefusal::Invalid => Self::Invalid,
            ConsoleRefusal::Forbidden { hint } => Self::Forbidden(hint),
            ConsoleRefusal::Managed => Self::Managed,
            ConsoleRefusal::Unmanaged => Self::Unmanaged,
            ConsoleRefusal::Unsupported => Self::Unsupported,
        }
    }
}

impl From<ConsoleRefusal> for ApiError {
    fn from(r: ConsoleRefusal) -> Self {
        Self::CommandRefused(r.into())
    }
}

/// The link's refusal at submit or at the pick, as the same answer either way.
impl From<ConsoleRefused> for ApiError {
    fn from(r: ConsoleRefused) -> Self {
        match r {
            ConsoleRefused::LinkNotReady => Self::LinkNotReady,
            ConsoleRefused::Busy => Self::Busy,
            ConsoleRefused::Stale => Self::CommandRefused(Refusal::Stale),
            ConsoleRefused::AboveInstallerMax => Self::CommandRefused(Refusal::AboveInstallerMax),
            ConsoleRefused::Fault => Self::CommandRefused(Refusal::Fault),
            ConsoleRefused::TooSoon { retry_after_s } => {
                Self::CommandRefused(Refusal::TooSoon { retry_after_s })
            }
            ConsoleRefused::CapacityMismatch => Self::CommandRefused(Refusal::CapacityMismatch),
            ConsoleRefused::Charging => Self::CommandRefused(Refusal::Charging),
            ConsoleRefused::Invalid => Self::CommandRefused(Refusal::Invalid),
            ConsoleRefused::FirmwareUpdate => Self::CommandRefused(Refusal::FirmwareUpdate),
            ConsoleRefused::Rfid => Self::CommandRefused(Refusal::Rfid),
        }
    }
}

/// Reply bytes shown, before escaping (design D4).
pub const REPLY_MAX: usize = 48;

/// `reply` of the answer: the reply tokens cut to [`REPLY_MAX`] bytes, then every byte outside
/// `0x20..=0x7E` as `\xhh`, so `$GI`'s raw bytes are safe.
fn escape_reply(text: &str) -> heapless::String<{ REPLY_MAX * 4 }> {
    let mut out = heapless::String::new();
    for &b in text.as_bytes().iter().take(REPLY_MAX) {
        if printable(b) {
            // Cannot fail: at most four bytes per input byte.
            let _ = out.push(char::from(b));
        } else {
            let _ = out.push_str("\\x");
            let _ = out.push(char::from(HEX[usize::from(b >> 4)]));
            let _ = out.push(char::from(HEX[usize::from(b & 15)]));
        }
    }
    out
}

/// `outcome` of the answer, also the firmware's `console: #<id> <outcome>` line.
pub const fn outcome_name(r: &ConsoleResult) -> &'static str {
    match r {
        ConsoleResult::Ok(_) => "ok",
        ConsoleResult::Nk(_) => "nk",
        ConsoleResult::Unconfirmed => "unconfirmed",
        ConsoleResult::LinkLost => "link_lost",
        ConsoleResult::Expired => "expired",
        ConsoleResult::Refused(_) => "refused",
    }
}

/// `effect` of the answer, also the firmware's `console: #<id> note: <effect>` line.
pub const fn effect_name(e: ConsoleEffect) -> &'static str {
    match e {
        ConsoleEffect::None => "none",
        ConsoleEffect::Restored => "restored",
        ConsoleEffect::Kept => "kept",
        ConsoleEffect::NotUndone => "not_undone",
    }
}

#[derive(Serialize)]
struct RapiConsoleDoc {
    rapi_console: bool,
}

/// 200 `{rapi_console}`.
pub fn render_toggle(on: bool, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    render::json(200, &RapiConsoleDoc { rapi_console: on }, buf)
}

#[derive(Serialize)]
struct AnswerDoc<'a> {
    id: u32,
    command: &'a str,
    outcome: &'static str,
    reply: &'a str,
    effect: &'static str,
}

/// The answer of `POST installer/console/rapi` for `command`: 200 with the outcome of its
/// exchange, or the refusal the link ended it with (the same error as a refusal at submit).
pub fn render_answer(
    command: &ConsoleCommand,
    outcome: &ConsoleOutcome,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    let reply_text = match &outcome.result {
        ConsoleResult::Refused(r) => return render::error((*r).into(), buf),
        ConsoleResult::Ok(text) | ConsoleResult::Nk(text) => escape_reply(text),
        _ => heapless::String::new(),
    };
    let canonical = command.canonical().unwrap_or_default();
    render::json(
        200,
        &AnswerDoc {
            id: outcome.id,
            command: &canonical,
            outcome: outcome_name(&outcome.result),
            reply: &reply_text,
            effect: effect_name(outcome.effect),
        },
        buf,
    )
}

/// What the open log may show of a command the installer typed (design D7): the canonical form
/// when it parsed, else its first token if that is a command code (`$?[A-Z][A-Z0-9]`), else
/// nothing. Text typed into a refused command never reaches the log.
pub fn shown(input: &[u8]) -> heapless::String<65> {
    let mut out = heapless::String::new();
    if let Ok(command) = ConsoleCommand::parse(input) {
        if let Some(canonical) = command.canonical() {
            return canonical;
        }
    }
    let first = input
        .trim_ascii()
        .split(|&b| b == b' ')
        .next()
        .unwrap_or_default();
    let code = first.strip_prefix(b"$").unwrap_or(first);
    if matches!(code, [b'A'..=b'Z', b'A'..=b'Z' | b'0'..=b'9']) {
        for &b in first {
            // Cannot fail: at most three bytes.
            let _ = out.push(char::from(b));
        }
    }
    out
}
