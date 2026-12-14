//! The commands the debug console may send (change `m1-debug-console`, design D1).
//!
//! [`ConsoleCommand`] is a type of its own: it has no conversion to [`Command`] or
//! [`crate::InstallerCommand`], so nothing that takes those can be fed from the console,
//! and a forbidden command has no variant to be built from. The link encodes it at send
//! time with its own sequence id and checksum; the console never supplies bytes.

use crate::command::Command;
use crate::frame::{frame_with, EncodeError, Frame, SeqId};
use core::fmt::Write;

/// Longest console input, after trimming (spec "Console commands are typed").
const MAX_INPUT_LEN: usize = 32;

/// Second letters of the 22 allowed `$G` reads (spec "Allowed console commands").
const READ_CODES: &[u8] = b"0345ACDEFGHIMOPRSTUVYZ";

/// One of the 22 controller reads, no argument.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ConsoleRead(u8);

impl core::fmt::Debug for ConsoleRead {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "G{}", self.code())
    }
}

impl ConsoleRead {
    /// The letter after `$G`, upper case.
    pub fn code(self) -> char {
        char::from(self.0)
    }
}

/// A command the console may send. Variants and wire forms are design D1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsoleCommand {
    Read(ConsoleRead),
    /// `$SC a V`, 6..=255 A; the installer maximum is a guard of the link, not of the type.
    SetCurrentVolatile(u8),
    /// `$FS`.
    Sleep,
    /// `$FD`.
    Disable,
    /// `$FE`.
    Enable,
    /// `$FR`.
    Restart,
    /// `$FP x y text`, text sent as typed.
    LcdPrint {
        x: u8,
        y: u8,
        text: heapless::String<16>,
    },
    /// `$FB c`, 0..=7.
    LcdBacklight(u8),
}

/// Why a typed command was refused for what it is (spec "Console refusal reasons").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleRefusal {
    Invalid,
    Forbidden { hint: Option<ConsoleHint> },
    Managed,
    Unmanaged,
    Unsupported,
}

/// A suggestion attached to a `forbidden` refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleHint {
    /// `$SC n` without `V` is the persistent write; `$SC n V` is the volatile one.
    VolatileCurrent(u8),
}

impl ConsoleHint {
    pub fn text(self) -> heapless::String<40> {
        let mut out = heapless::String::new();
        match self {
            ConsoleHint::VolatileCurrent(a) => {
                // Cannot overflow: at most "volatile only: `$SC 255 V`" (27 bytes).
                let _ = write!(out, "volatile only: `$SC {a} V`");
            }
        }
        out
    }
}

impl ConsoleCommand {
    /// Parses a typed command. Total: any bytes give `Ok` or `Err`, never a panic.
    ///
    /// Leading and trailing spaces of the whole input are trimmed; tokens are separated by
    /// exactly one space (nothing is collapsed, so `$FP` text is sent as typed or refused);
    /// the `$` is optional and command letters are case-insensitive; numbers are plain
    /// decimal without sign or leading zeros, so the encoding equals the typed text apart
    /// from case and `$`.
    pub fn parse(input: &[u8]) -> Result<ConsoleCommand, ConsoleRefusal> {
        let trimmed = trim_spaces(input);
        if trimmed.is_empty() || trimmed.len() > MAX_INPUT_LEN {
            return Err(ConsoleRefusal::Invalid);
        }
        let printable = trimmed
            .iter()
            .all(|b| (0x20..0x7F).contains(b) && !matches!(b, b':' | b'^' | b'*'));
        if !printable {
            return Err(ConsoleRefusal::Invalid);
        }
        let body = trimmed.strip_prefix(b"$").unwrap_or(trimmed);
        if body.is_empty() || body.contains(&b'$') {
            return Err(ConsoleRefusal::Invalid);
        }
        let text = core::str::from_utf8(body).map_err(|_| ConsoleRefusal::Invalid)?;

        let mut tokens: heapless::Vec<&str, 16> = heapless::Vec::new();
        for token in text.split(' ') {
            if token.is_empty() {
                return Err(ConsoleRefusal::Invalid);
            }
            tokens.push(token).map_err(|_| ConsoleRefusal::Invalid)?;
        }
        let cmd = classify(text, &tokens)?;
        // An accepted command always encodes: refuse here what the link's encoder would
        // refuse, the frame length with its sequence id included (every id is two hex
        // digits, so `FIRST` stands for any).
        cmd.encode(SeqId::FIRST)
            .map_err(|_| ConsoleRefusal::Invalid)?;
        Ok(cmd)
    }

    /// The text a client would have typed, in canonical form: `$` and the wire body.
    /// `None` for a hand-built command that does not encode (a parsed one always does).
    pub fn canonical(&self) -> Option<heapless::String<65>> {
        let mut body: heapless::String<64> = heapless::String::new();
        self.write_body(&mut body).ok()?;
        let mut out = heapless::String::new();
        out.push('$').ok()?;
        out.push_str(&body).ok()?;
        Some(out)
    }

    /// The whole frame with the link's sequence id and checksum.
    pub(crate) fn encode(&self, seq: SeqId) -> Result<Frame, EncodeError> {
        frame_with(seq, |out| self.write_body(out))
    }

    /// Writes `CMD args` (no `$`, no seq id, no checksum), reusing [`Command::write_body`]
    /// for the variants it shares with the normal command set.
    pub(crate) fn write_body(&self, out: &mut heapless::String<64>) -> Result<(), EncodeError> {
        match self {
            ConsoleCommand::Read(read) => {
                write!(out, "G{}", read.code()).map_err(|_| EncodeError::FrameTooLong)
            }
            ConsoleCommand::Restart => out.write_str("FR").map_err(|_| EncodeError::FrameTooLong),
            ConsoleCommand::LcdBacklight(c) => {
                if *c > 7 {
                    return Err(EncodeError::InvalidArgument);
                }
                write!(out, "FB {c}").map_err(|_| EncodeError::FrameTooLong)
            }
            ConsoleCommand::SetCurrentVolatile(a) => {
                Command::SetCurrentVolatile(*a).write_body(out)
            }
            ConsoleCommand::Sleep => Command::Sleep.write_body(out),
            ConsoleCommand::Disable => Command::Disable.write_body(out),
            ConsoleCommand::Enable => Command::Enable.write_body(out),
            ConsoleCommand::LcdPrint { x, y, text } => Command::LcdPrint {
                x: *x,
                y: *y,
                text: text.clone(),
            }
            .write_body(out),
        }
    }
}

fn trim_spaces(mut bytes: &[u8]) -> &[u8] {
    while let [b' ', rest @ ..] = bytes {
        bytes = rest;
    }
    while let [rest @ .., b' '] = bytes {
        bytes = rest;
    }
    bytes
}

fn is(token: &str, upper: &str) -> bool {
    token.eq_ignore_ascii_case(upper)
}

/// Plain decimal, no sign, no leading zero: what the encoder would print back.
fn number(token: &str) -> Option<u8> {
    let digits = !token.is_empty() && token.bytes().all(|b| b.is_ascii_digit());
    if !digits || (token.len() > 1 && token.starts_with('0')) {
        return None;
    }
    token.parse().ok()
}

/// Sorts a tokenised input into a command or a refusal class (design D1). A command refused
/// for what it is gets its class whatever its arguments; only allowed commands check them.
fn classify(text: &str, tokens: &[&str]) -> Result<ConsoleCommand, ConsoleRefusal> {
    use ConsoleRefusal::{Forbidden, Invalid, Managed, Unmanaged, Unsupported};
    let [cmd, args @ ..] = tokens else {
        return Err(Invalid);
    };
    let cmd = *cmd;
    let forbidden = Forbidden { hint: None };

    // Every command code is two letters (or a letter and a digit): anything else is unknown.
    let [c0, c1] = cmd.as_bytes() else {
        return Err(Unsupported);
    };
    let code = [c0.to_ascii_uppercase(), c1.to_ascii_uppercase()];

    let no_args = |cmd: ConsoleCommand| {
        if args.is_empty() {
            Ok(cmd)
        } else {
            Err(Invalid)
        }
    };
    match &code {
        [b'G', letter] if READ_CODES.contains(letter) => {
            no_args(ConsoleCommand::Read(ConsoleRead(*letter)))
        }
        b"FS" => no_args(ConsoleCommand::Sleep),
        b"FD" => no_args(ConsoleCommand::Disable),
        b"FE" => no_args(ConsoleCommand::Enable),
        b"FR" => no_args(ConsoleCommand::Restart),
        b"SC" => classify_set_current(args),
        b"FB" => match args {
            [c] => match number(c) {
                Some(c @ 0..=7) => Ok(ConsoleCommand::LcdBacklight(c)),
                _ => Err(Invalid),
            },
            _ => Err(Invalid),
        },
        b"FP" => classify_lcd_print(text, args),
        b"FF" => classify_feature(args),
        b"SY" => match args {
            ["165"] => Err(forbidden),
            _ => Err(Managed),
        },
        b"SV" | b"SB" | b"F1" => Err(Managed),
        b"SK" => Err(if args.is_empty() {
            forbidden
        } else {
            Unmanaged
        }),
        b"FC" | b"Z0" | b"FO" | b"SA" | b"S2" | b"SL" | b"SR" => Err(forbidden),
        b"S0" | b"S1" | b"S3" | b"S4" | b"S5" | b"SH" | b"SM" | b"ST" => Err(Unmanaged),
        _ => Err(Unsupported),
    }
}

fn classify_set_current(args: &[&str]) -> Result<ConsoleCommand, ConsoleRefusal> {
    use ConsoleRefusal::{Forbidden, Invalid};
    match args {
        [a, flag] if is(flag, "V") => match number(a) {
            Some(a) if a >= 6 => Ok(ConsoleCommand::SetCurrentVolatile(a)),
            _ => Err(Invalid),
        },
        // `$SC n M` writes the controller's hardware maximum.
        [a, flag] if is(flag, "M") && number(a).is_some() => Err(Forbidden { hint: None }),
        // `$SC n` is the persistent EEPROM write: the volatile form is one letter away.
        [a] => match number(a) {
            Some(a) if a >= 6 => Err(Forbidden {
                hint: Some(ConsoleHint::VolatileCurrent(a)),
            }),
            Some(_) => Err(Forbidden { hint: None }),
            None => Err(Invalid),
        },
        _ => Err(Invalid),
    }
}

fn classify_lcd_print(text: &str, args: &[&str]) -> Result<ConsoleCommand, ConsoleRefusal> {
    use ConsoleRefusal::Invalid;
    let [x, y, _, ..] = args else {
        return Err(Invalid);
    };
    let (Some(x), Some(y)) = (number(x), number(y)) else {
        return Err(Invalid);
    };
    // The text is everything after "FP x y ", spaces included (already single).
    let rest = text.splitn(4, ' ').nth(3).ok_or(Invalid)?;
    crate::command::check_lcd_text(rest).map_err(|_| Invalid)?;
    match Command::lcd_print(x, y, rest) {
        Ok(Command::LcdPrint { x, y, text }) => Ok(ConsoleCommand::LcdPrint { x, y, text }),
        _ => Err(Invalid),
    }
}

/// `$FF <letter> <0|1>`: the checks D F G R T V O Z P L are forbidden to disable and managed
/// by the link to enable, `B` is managed, `E` (echo) is forbidden in any form.
fn classify_feature(args: &[&str]) -> Result<ConsoleCommand, ConsoleRefusal> {
    use ConsoleRefusal::{Forbidden, Invalid, Managed, Unsupported};
    let Some(letter) = args.first().filter(|l| l.len() == 1) else {
        return Err(Invalid);
    };
    let [letter] = letter.as_bytes() else {
        return Err(Invalid);
    };
    let letter = letter.to_ascii_uppercase();
    if letter == b'E' {
        return Err(Forbidden { hint: None });
    }
    let known = b"BDFGRTVOZPL".contains(&letter);
    match args {
        [_, value] if known => match *value {
            "0" if letter != b'B' => Err(Forbidden { hint: None }),
            "0" | "1" => Err(Managed),
            _ => Err(Invalid),
        },
        [_, _] => Err(Unsupported),
        _ => Err(Invalid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shared variants go through `Command::write_body`: same bytes as the normal set.
    #[test]
    fn shared_variants_encode_like_command() {
        let pairs = [
            (
                ConsoleCommand::SetCurrentVolatile(16),
                Command::SetCurrentVolatile(16),
            ),
            (ConsoleCommand::Sleep, Command::Sleep),
            (ConsoleCommand::Enable, Command::Enable),
            (ConsoleCommand::Disable, Command::Disable),
            (
                ConsoleCommand::LcdPrint {
                    x: 1,
                    y: 0,
                    text: heapless::String::try_from("Nova").unwrap(),
                },
                Command::lcd_print(1, 0, "Nova").unwrap(),
            ),
        ];
        for (console, normal) in &pairs {
            let (mut a, mut b) = (heapless::String::new(), heapless::String::new());
            console.write_body(&mut a).unwrap();
            normal.write_body(&mut b).unwrap();
            assert_eq!(a, b);
        }
    }
}
