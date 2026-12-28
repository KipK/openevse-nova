//! What the two-line display of the controller shows (change `m4-controller-display`, design D1 to
//! D5).
//!
//! The caller gives a level, the [`Screen`] wanted; the link owns what the controller shows and sends
//! the differences, one command at a time, when nothing else can leave: no text is ever queued. A
//! command counts as shown from the moment it leaves, and as unknown if it is refused or gets no
//! answer. Whatever may have drawn over it meanwhile (a menu, a fault) makes it unknown at once, so
//! that the answer still to come proves nothing.
//!
//! A display command says nothing about the link: neither its answer nor its failure touches the count
//! of failures (D3), or anything outside [`DisplayState`].
use super::ops::Op;
use super::reconcile::is_fault_state;
use super::{after, Link, Phase};
use crate::command::{is_lcd_char, Command, MAX_LCD_COLOUR, MAX_LCD_SPACES};
use crate::typed::Variant;
use core::ops::Range;

/// Least time between two display commands.
const SPACING_MS: u64 = 250;
/// Silence after a display command refused or not answered.
const RETRY_MS: u64 = 10_000;
/// The same after a `$F0 1`, while the controller is in a fault.
const FAULT_RETRY_MS: u64 = 2000;
/// From a `$F0 0` to the next one, and everything after it, whatever the controller shows by then.
const REPEAT_MS: u64 = 60_000;
/// `ECVF_UI_IN_MENU`: the controller's own menu is open.
pub(super) const VFLAG_IN_MENU: u16 = 0x0800;
/// From this generation and minor version on, the controller shows its faults on a display left to
/// Nova (D1).
const FIRST_VERSION: (u8, u8) = (8, 2);

const COLUMNS: u8 = 16;
type Line = [u8; COLUMNS as usize];
/// Differs from every character that Nova writes.
const UNKNOWN: u8 = 0;

/// What the display must show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// The controller's own text.
    Controller,
    Nova(ScreenText),
}

/// Two whole lines and a backlight colour, such as the controller takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenText {
    lines: [Line; 2],
    colour: u8,
}

impl ScreenText {
    /// Each line is filled with spaces, or cut, to 16 characters; a character that no frame can carry
    /// becomes a `?`. `colour` is the one of `$FB`, 0 for off; above 7, white.
    pub fn new(lines: [&str; 2], colour: u8) -> ScreenText {
        ScreenText {
            lines: lines.map(|text| {
                let mut line = [b' '; COLUMNS as usize];
                for (cell, c) in line.iter_mut().zip(text.chars()) {
                    let byte = u8::try_from(c).ok().filter(|b| is_lcd_char(*b));
                    *cell = byte.unwrap_or(b'?');
                }
                line
            }),
            colour: colour.min(MAX_LCD_COLOUR),
        }
    }

    /// The backlight colour, as `$FB` takes it.
    pub const fn colour(&self) -> u8 {
        self.colour
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Writer {
    Nova,
    Controller,
}

/// A display command. What it writes is taken from the screen wanted as the frame leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DisplayOp {
    /// `$F0`.
    Writer(Writer),
    /// `$FP`.
    Text(Span),
    /// `$FB`.
    Backlight,
}

/// The columns `from..to` of a line. Only [`DisplayState::first_difference`] makes one, within them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    line: u8,
    from: u8,
    to: u8,
}

impl Span {
    fn indexes(self) -> (usize, Range<usize>) {
        (
            usize::from(self.line),
            usize::from(self.from)..usize::from(self.to),
        )
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DisplayState {
    /// `None` until the first [`Link::set_screen`]: nothing is sent.
    wanted: Option<Screen>,
    /// Who the controller was told writes.
    writer: Option<Writer>,
    /// What it shows of Nova's: [`UNKNOWN`] or the character, and the colour.
    lines: [Line; 2],
    colour: Option<u8>,
    /// No display command before this time,
    next_ms: u64,
    /// nor before this one, except a `$F0 1` in a fault,
    retry_ms: u64,
    /// which waits for this one.
    fault_retry_ms: u64,
    /// When `$F0 0` leaves again, and everything after it.
    repeat_ms: u64,
}

impl DisplayState {
    /// Nothing is known of the display any more.
    pub(super) fn forget(&mut self) {
        self.writer = None;
        self.lines = [[UNKNOWN; COLUMNS as usize]; 2];
        self.colour = None;
    }

    /// A menu or a fault of the controller goes over what Nova wrote. A display already given back is
    /// not concerned.
    pub(super) fn drawn_over(&mut self) {
        if self.writer != Some(Writer::Controller) {
            self.forget();
        }
    }

    /// The first characters that differ, up to the last one of their line or to the sixth space, for
    /// the next frame.
    fn first_difference(&self, text: &ScreenText) -> Option<Span> {
        let (line, (wanted, shown)) = (0u8..)
            .zip(text.lines.iter().zip(&self.lines))
            .find(|(_, (wanted, shown))| wanted != shown)?;
        let differs = |c: &u8| wanted[usize::from(*c)] != shown[usize::from(*c)];
        let from = (0..COLUMNS).find(differs)?;
        let last = (0..COLUMNS).rfind(differs)?;
        let to = (from..=last)
            .filter(|c| wanted[usize::from(*c)] == b' ')
            .nth(MAX_LCD_SPACES)
            .unwrap_or(last + 1);
        Some(Span { line, from, to })
    }
}

impl Link {
    /// The screen wanted from now on. Nothing is sent for the display before the first call.
    /// [`Link::next_deadline_ms`] may change: read it after this call. The first line goes first: one
    /// that changes faster than every 250 ms starves the second line and the colour.
    pub fn set_screen(&mut self, screen: Screen) {
        self.display.wanted = Some(screen);
    }

    /// The controller draws its faults whoever writes its display (D1).
    fn shows_its_faults(&self) -> bool {
        matches!(
            self.snapshot.variant(),
            Variant::Known { generation, minor, .. } if (generation, minor) >= FIRST_VERSION
        )
    }

    /// The next display command and the time it may leave, for the pick and for the next deadline
    /// alike.
    pub(super) fn display_next(&self) -> Option<(DisplayOp, u64)> {
        let d = &self.display;
        let wanted = d.wanted.as_ref()?;
        let vflags = self.snapshot.vflags.map_or(0, |v| v.value);
        if self.phase != Phase::Synced || vflags & VFLAG_IN_MENU != 0 {
            return None;
        }
        let in_fault = self.observed_state().is_some_and(is_fault_state);
        let text = match wanted {
            Screen::Nova(text) if !in_fault && self.shows_its_faults() => text,
            _ if d.writer == Some(Writer::Controller) => return None,
            _ => {
                let retry_ms = if in_fault {
                    d.fault_retry_ms
                } else {
                    d.retry_ms
                };
                return Some((
                    DisplayOp::Writer(Writer::Controller),
                    d.next_ms.max(retry_ms),
                ));
            }
        };
        let take = DisplayOp::Writer(Writer::Nova);
        let (op, at_ms) = if d.writer != Some(Writer::Nova) || self.now_ms >= d.repeat_ms {
            (take, 0)
        } else if let Some(span) = d.first_difference(text) {
            (DisplayOp::Text(span), 0)
        } else if d.colour != Some(text.colour) {
            (DisplayOp::Backlight, 0)
        } else {
            (take, d.repeat_ms)
        };
        Some((op, at_ms.max(d.next_ms).max(d.retry_ms)))
    }

    pub(super) fn display_pick(&self) -> Option<Op> {
        let (op, at_ms) = self.display_next()?;
        (self.now_ms >= at_ms).then_some(Op::Display(op))
    }

    pub(super) fn display_command(&self, op: DisplayOp) -> Option<Command> {
        match (op, &self.display.wanted) {
            (DisplayOp::Writer(writer), _) => {
                Some(Command::LcdByController(writer == Writer::Controller))
            }
            (DisplayOp::Text(span), Some(Screen::Nova(text))) => {
                let (line, columns) = span.indexes();
                let part = core::str::from_utf8(&text.lines[line][columns]).ok()?;
                Command::lcd_print(span.from, span.line, part).ok()
            }
            (DisplayOp::Backlight, Some(Screen::Nova(text))) => {
                Some(Command::LcdBacklight(text.colour))
            }
            // Never picked for the controller's own text.
            _ => None,
        }
    }

    /// The frame leaves: what it writes counts as shown.
    pub(super) fn display_sent(&mut self, op: DisplayOp) {
        let now = self.now_ms;
        let d = &mut self.display;
        d.next_ms = after(now, SPACING_MS);
        match (op, &d.wanted) {
            (DisplayOp::Writer(writer), _) => {
                d.forget();
                d.writer = Some(writer);
                d.repeat_ms = after(now, REPEAT_MS);
            }
            (DisplayOp::Text(span), Some(Screen::Nova(text))) => {
                let (line, columns) = span.indexes();
                d.lines[line][columns.clone()].copy_from_slice(&text.lines[line][columns]);
            }
            (DisplayOp::Backlight, Some(Screen::Nova(text))) => {
                d.colour = Some(text.colour);
            }
            _ => {}
        }
    }

    /// Refused, or no answer: what it wrote is unknown.
    pub(super) fn display_failed(&mut self, op: DisplayOp) {
        let now = self.now_ms;
        let d = &mut self.display;
        d.retry_ms = after(now, RETRY_MS);
        match op {
            DisplayOp::Writer(writer) => {
                d.writer = None;
                if writer == Writer::Controller {
                    d.fault_retry_ms = after(now, FAULT_RETRY_MS);
                }
            }
            DisplayOp::Text(span) => {
                let (line, columns) = span.indexes();
                d.lines[line][columns].fill(UNKNOWN);
            }
            DisplayOp::Backlight => d.colour = None,
        }
    }
}
