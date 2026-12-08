use crate::frame::{checksum, SeqId};
use core::str::FromStr;

/// Payload of a reply: the text between `$OK`/`$NK` and the `:SS` token.
pub type Payload = heapless::String<64>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyKind {
    Ok,
    Nk,
}

/// `$OK`/`$NK` response. `seq` is `None` for the controller's answer to a command it
/// could not checksum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub kind: ReplyKind,
    pub seq: Option<SeqId>,
    pub data: Payload,
}

/// `$AT st pilot amps vflags` (state and pilot hex, amps decimal, vflags hex).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateEvent {
    pub state: u8,
    pub pilot: u8,
    pub current_a: u8,
    pub vflags: u16,
}

/// `$AB postcode version`: the controller rebooted, all volatile state is lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootEvent {
    pub postcode: u8,
    pub version: heapless::String<24>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    State(StateEvent),
    Boot(BootEvent),
    /// `$AN n`: front button, n != 0 is a long press.
    Button {
        long_press: bool,
    },
    /// `$WF mode` (hex).
    Wifi {
        mode: u8,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inbound {
    Reply(Reply),
    Event(Event),
    /// Checksum present but wrong. Not decoded, must not match any pending command.
    Corrupt,
    /// No `^XK` checksum. Not decoded.
    Unchecked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// Empty, not starting with `$`, or non-printable bytes.
    Malformed,
    UnknownFrame,
    /// Sequence token present but not `:` + two hex digits in 01..=FF.
    BadSeq,
    MissingField,
    BadField,
}

/// Decode one line as delivered by `LineReader` (`$` first, CR excluded).
pub fn decode(line: &[u8]) -> Result<Inbound, DecodeError> {
    if line.first() != Some(&b'$') {
        return Err(DecodeError::Malformed);
    }
    let Some(caret) = line.iter().rposition(|&b| b == b'^') else {
        return Ok(Inbound::Unchecked);
    };
    let (covered, tail) = line.split_at(caret);
    let sum = tail.get(1..).unwrap_or_default();
    match parse_hex_byte(sum) {
        Some(expected) if expected == checksum(covered) => {}
        _ => return Ok(Inbound::Corrupt),
    }
    let body = core::str::from_utf8(&covered[1..]).map_err(|_| DecodeError::Malformed)?;
    if !body.bytes().all(|b| (0x20..0x7F).contains(&b)) {
        return Err(DecodeError::Malformed);
    }

    let mut tokens = body.split_ascii_whitespace();
    let name = tokens.next().ok_or(DecodeError::Malformed)?;
    match name {
        "OK" => reply(ReplyKind::Ok, body),
        "NK" => reply(ReplyKind::Nk, body),
        "AT" => state_event(tokens),
        "AB" => boot_event(tokens),
        "AN" => {
            let n: u32 = field(tokens.next(), 10)?;
            Ok(Inbound::Event(Event::Button { long_press: n != 0 }))
        }
        "WF" => {
            let mode = field(tokens.next(), 16)?;
            Ok(Inbound::Event(Event::Wifi { mode }))
        }
        _ => Err(DecodeError::UnknownFrame),
    }
}

fn parse_hex_byte(s: &[u8]) -> Option<u8> {
    if s.len() != 2 || !s.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    u8::from_str_radix(core::str::from_utf8(s).ok()?, 16).ok()
}

fn reply(kind: ReplyKind, body: &str) -> Result<Inbound, DecodeError> {
    // `body` starts with the two-letter status, possibly after spaces (the caller found it
    // with `split_ascii_whitespace`); the rest is data plus optional `:SS`.
    let rest = body
        .trim_start()
        .get(2..)
        .ok_or(DecodeError::Malformed)?
        .trim();
    let (data, seq) = match rest.rsplit_once(' ').or(Some(("", rest))) {
        Some((head, last)) if last.starts_with(':') => (head.trim_end(), Some(parse_seq(last)?)),
        _ => (rest, None),
    };
    let data = Payload::from_str(data).map_err(|_| DecodeError::Malformed)?;
    Ok(Inbound::Reply(Reply { kind, seq, data }))
}

fn parse_seq(token: &str) -> Result<SeqId, DecodeError> {
    let digits = token.strip_prefix(':').ok_or(DecodeError::BadSeq)?;
    if digits.len() != 2 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(DecodeError::BadSeq);
    }
    let raw = u8::from_str_radix(digits, 16).map_err(|_| DecodeError::BadSeq)?;
    SeqId::new(raw).ok_or(DecodeError::BadSeq)
}

pub(crate) fn field<T: FromRadix>(token: Option<&str>, radix: u32) -> Result<T, DecodeError> {
    let token = token.ok_or(DecodeError::MissingField)?;
    T::from_radix(token, radix).ok_or(DecodeError::BadField)
}

/// Strict integer parsing: digits only (no sign, no `+`) in the given base.
pub(crate) trait FromRadix: Sized {
    fn from_radix(s: &str, radix: u32) -> Option<Self>;
}

macro_rules! impl_from_radix {
    ($($t:ty),*) => {$(
        impl FromRadix for $t {
            fn from_radix(s: &str, radix: u32) -> Option<Self> {
                if s.is_empty() || !s.bytes().all(|b| (b as char).is_digit(radix)) {
                    return None;
                }
                <$t>::from_str_radix(s, radix).ok()
            }
        }
    )*};
}
impl_from_radix!(u8, u16, u32, u64);

fn state_event<'a>(mut tokens: impl Iterator<Item = &'a str>) -> Result<Inbound, DecodeError> {
    let state = field(tokens.next(), 16)?;
    let pilot = field(tokens.next(), 16)?;
    let current_a = field(tokens.next(), 10)?;
    let vflags = field(tokens.next(), 16)?;
    Ok(Inbound::Event(Event::State(StateEvent {
        state,
        pilot,
        current_a,
        vflags,
    })))
}

fn boot_event<'a>(mut tokens: impl Iterator<Item = &'a str>) -> Result<Inbound, DecodeError> {
    let postcode = field(tokens.next(), 16)?;
    let version = tokens.next().ok_or(DecodeError::MissingField)?;
    let version = heapless::String::from_str(version).map_err(|_| DecodeError::BadField)?;
    Ok(Inbound::Event(Event::Boot(BootEvent { postcode, version })))
}

/// Outcome of matching a reply against the one pending command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Correlation {
    /// Same sequence id: the pending command completes (`reply.kind` says OK or NK).
    Matched,
    /// Different or missing sequence id on an `$OK`: discard, keep waiting.
    Stale,
    /// `$NK` without sequence id: the controller could not read our command
    /// ("controller reported checksum error"); the pending command is rejected.
    ControllerChecksumError,
}

/// Pure correlation; the caller owns the pending state. Events never reach this function
/// (they are `Inbound::Event`), so they cannot complete a command.
pub fn correlate(pending: SeqId, reply: &Reply) -> Correlation {
    match (reply.seq, reply.kind) {
        (Some(seq), _) if seq == pending => Correlation::Matched,
        (None, ReplyKind::Nk) => Correlation::ControllerChecksumError,
        _ => Correlation::Stale,
    }
}
