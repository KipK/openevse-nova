/// Capacity of the line buffer. Controller replies are at most ~40 bytes.
pub const LINE_CAP: usize = 64;

/// Byte-fed line assembler. CR terminates, LF is ignored, anything before `$` is junk
/// (boot `0\r\n`), a new `$` restarts the line, over-long lines are dropped silently.
#[derive(Debug)]
pub struct LineReader {
    buf: heapless::Vec<u8, LINE_CAP>,
    collecting: bool,
    overflowed: bool,
    dropped_lines: u32,
}

impl Default for LineReader {
    fn default() -> Self {
        Self::new()
    }
}

impl LineReader {
    pub const fn new() -> Self {
        LineReader {
            buf: heapless::Vec::new(),
            collecting: false,
            overflowed: false,
            dropped_lines: 0,
        }
    }

    /// Number of over-long lines discarded so far (diagnostics only).
    pub fn dropped_lines(&self) -> u32 {
        self.dropped_lines
    }

    /// Feed one byte. Returns a complete line (starting at `$`, CR excluded) when this
    /// byte was its terminator. The slice is valid until the next call.
    pub fn push(&mut self, byte: u8) -> Option<&[u8]> {
        match byte {
            b'$' => {
                self.buf.clear();
                self.overflowed = false;
                self.collecting = true;
                // Cannot fail: buffer was just cleared and CAP > 0.
                let _ = self.buf.push(byte);
                None
            }
            b'\n' => None,
            b'\r' => {
                let complete = self.collecting && !self.overflowed;
                if self.collecting && self.overflowed {
                    self.dropped_lines = self.dropped_lines.saturating_add(1);
                }
                self.collecting = false;
                self.overflowed = false;
                if complete {
                    Some(&self.buf)
                } else {
                    None
                }
            }
            _ if !self.collecting => None,
            _ => {
                if self.buf.push(byte).is_err() {
                    self.overflowed = true;
                }
                None
            }
        }
    }
}
