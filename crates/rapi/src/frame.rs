use crate::command::Command;
use core::fmt::Write;

/// Longest frame the AVR accepts, `$` to checksum, CR excluded. Longer lines are dropped
/// silently by the controller (no reply), so we refuse to emit them.
pub const MAX_FRAME_LEN: usize = 31;
/// The controller tokenizer holds at most 10 tokens (command, args and the `:SS` token).
pub const MAX_FRAME_TOKENS: usize = 10;

/// Sequence id, 0x01..=0xFF. Zero is the controller's "no sequence id" marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeqId(u8);

impl SeqId {
    pub const FIRST: SeqId = SeqId(1);

    pub const fn new(raw: u8) -> Option<SeqId> {
        if raw == 0 {
            None
        } else {
            Some(SeqId(raw))
        }
    }

    pub const fn get(self) -> u8 {
        self.0
    }

    /// Next id, skipping 0 on wrap (0xFF -> 0x01).
    pub const fn next(self) -> SeqId {
        if self.0 == 0xFF {
            SeqId(1)
        } else {
            SeqId(self.0 + 1)
        }
    }
}

/// A complete frame ready for the UART, CR included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame(heapless::Vec<u8, 40>);

impl Frame {
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// Command is on the forbidden list (e.g. `FF G 0`). No frame is produced.
    Forbidden,
    /// Frame would exceed [`MAX_FRAME_LEN`].
    FrameTooLong,
    /// Frame would exceed [`MAX_FRAME_TOKENS`].
    TooManyTokens,
    /// Argument outside the range Nova allows (see `Command` docs).
    InvalidArgument,
    /// The [`crate::InstallerGrant`] has expired. No frame is produced.
    GrantExpired,
}

/// XOR of all bytes, as the controller computes it over everything before `^`.
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |acc, b| acc ^ b)
}

/// Encode `$<cmd> <args> :SS^XK\r`.
pub fn encode(command: &Command, seq: SeqId) -> Result<Frame, EncodeError> {
    frame_with(seq, |out| command.write_body(out))
}

/// Frames the body that `write_body` appends after `$`; shared with the installer encoder.
pub(crate) fn frame_with(
    seq: SeqId,
    write_body: impl FnOnce(&mut heapless::String<64>) -> Result<(), EncodeError>,
) -> Result<Frame, EncodeError> {
    let mut body: heapless::String<64> = heapless::String::new();
    body.push('$').map_err(|_| EncodeError::FrameTooLong)?;
    write_body(&mut body)?;
    write!(body, " :{:02X}", seq.get()).map_err(|_| EncodeError::FrameTooLong)?;

    // The controller starts a token at every space, even in a run.
    if body.split(' ').count() > MAX_FRAME_TOKENS {
        return Err(EncodeError::TooManyTokens);
    }
    // `^` + two hex digits.
    if body.len() + 3 > MAX_FRAME_LEN {
        return Err(EncodeError::FrameTooLong);
    }

    let mut out: heapless::Vec<u8, 40> = heapless::Vec::new();
    let tail = [
        b'^',
        hex_digit(checksum(body.as_bytes()) >> 4),
        hex_digit(checksum(body.as_bytes()) & 0xF),
        b'\r',
    ];
    out.extend_from_slice(body.as_bytes())
        .and_then(|_| out.extend_from_slice(&tail))
        .map_err(|_| EncodeError::FrameTooLong)?;
    Ok(Frame(out))
}

fn hex_digit(n: u8) -> u8 {
    b"0123456789ABCDEF"[usize::from(n & 0xF)]
}
