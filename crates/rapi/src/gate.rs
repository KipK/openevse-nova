//! Byte-loss guard between a lossy receive path (UART errors, a full buffer) and the
//! [`LineReader`](crate::LineReader).
//!
//! When bytes go missing in the middle of a line, the head of that line would otherwise be joined
//! to the tail of a later line, and the 8-bit XOR checksum accepts such a splice about one time in
//! 256: a reply with fields from two different replies. After any loss the gate drops every byte up
//! to the next CR and then forwards that CR alone, so the head already forwarded ends as a
//! truncated line that [`decode`](crate::decode) classes as `Unchecked` (no `^XK`) or `Corrupt`
//! (a cut checksum), never as a reply, and the next line starts clean. A head cut after its full
//! `^XK` is the line as sent. The drop ends at the first CR the sink takes: a CR that does not fit
//! is dropped too and the gate waits for the next one, so the drop lasts as long as the loss.

/// What one [`RxGate::forward`] call did, for logging once per stall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GateReport {
    /// This call lost bytes while the gate was passing them: a stall begins.
    pub stall_started: bool,
    /// The stall ended in this call (the closing CR was forwarded): bytes dropped during it,
    /// the cut bytes included.
    pub recovered_after: Option<u32>,
}

/// See the module documentation. Owned by the receiving task; no time, no allocation.
#[derive(Debug, Default)]
pub struct RxGate {
    resync: bool,
    dropped: u32,
}

impl RxGate {
    pub const fn new() -> Self {
        RxGate {
            resync: false,
            dropped: 0,
        }
    }

    /// True while bytes are being dropped up to the next CR.
    pub fn resyncing(&self) -> bool {
        self.resync
    }

    /// Bytes were lost before they reached the gate (a receive error). Returns true when this
    /// starts a stall (the gate was passing bytes).
    pub fn cut(&mut self) -> bool {
        let started = !self.resync;
        self.resync = true;
        started
    }

    /// Forward `bytes` in order through `sink`, which takes a prefix of what it is given and
    /// returns its length (0 when full).
    pub fn forward(&mut self, bytes: &[u8], mut sink: impl FnMut(&[u8]) -> usize) -> GateReport {
        let mut report = GateReport::default();
        let mut rest = bytes;
        while !rest.is_empty() {
            if self.resync {
                let Some(cr) = rest.iter().position(|&b| b == b'\r') else {
                    self.count(rest.len());
                    break;
                };
                self.count(cr);
                rest = rest.get(cr + 1..).unwrap_or_default();
                if sink(b"\r") == 1 {
                    self.resync = false;
                    report.recovered_after = Some(self.dropped);
                    self.dropped = 0;
                } else {
                    // The CR is lost too: drop up to the next one.
                    self.count(1);
                }
            } else {
                let taken = sink(rest).min(rest.len());
                rest = rest.get(taken..).unwrap_or_default();
                if !rest.is_empty() {
                    report.stall_started |= self.cut();
                }
            }
        }
        report
    }

    fn count(&mut self, n: usize) {
        self.dropped = self
            .dropped
            .saturating_add(u32::try_from(n).unwrap_or(u32::MAX));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checksum;

    /// A sink that takes at most `room` bytes overall.
    fn sink<'a>(
        out: &'a mut heapless::Vec<u8, 128>,
        room: &'a mut usize,
    ) -> impl FnMut(&[u8]) -> usize + 'a {
        move |b: &[u8]| {
            let n = b.len().min(*room);
            out.extend_from_slice(&b[..n]).unwrap();
            *room -= n;
            n
        }
    }

    #[test]
    fn passes_everything_when_nothing_is_lost() {
        let mut gate = RxGate::new();
        let (mut out, mut room) = (heapless::Vec::new(), 100);
        let r = gate.forward(b"$OK 1^20\r$OK 2^23\r", sink(&mut out, &mut room));
        assert_eq!(r, GateReport::default());
        assert_eq!(&out[..], b"$OK 1^20\r$OK 2^23\r");
    }

    /// The splice the gate exists for: the head `$OK 1` joined to the tail ` 0^XX` of a later
    /// reply `$OK Ap 0^XX` carries a valid checksum (`'1' == 'A' ^ 'p'`).
    #[test]
    fn a_head_cut_by_a_full_sink_is_closed_and_never_spliced() {
        let later = b"$OK Ap 0";
        assert_eq!(
            checksum(b"$OK 1 0"),
            checksum(later),
            "precondition: the splice checks"
        );
        let mut gate = RxGate::new();
        let mut out = heapless::Vec::<u8, 128>::new();
        // Room for `$OK 1` only.
        let mut room = 5;
        let r = gate.forward(b"$OK 1 7^2A\r$OK Ap", sink(&mut out, &mut room));
        assert!(r.stall_started);
        assert!(gate.resyncing());
        // Room again: the rest of the later reply is dropped up to its CR, then the CR passes.
        let mut room = 100;
        let r = gate.forward(b" 0^XX\r$OK 3^22\r", sink(&mut out, &mut room));
        assert_eq!(r.recovered_after, Some(5 + 1 + 6 + 5));
        assert!(!gate.resyncing());
        assert_eq!(&out[..], b"$OK 1\r$OK 3^22\r");
    }

    #[test]
    fn a_cr_that_does_not_fit_keeps_the_gate_closed_to_the_next_one() {
        let mut gate = RxGate::new();
        let mut out = heapless::Vec::<u8, 128>::new();
        assert!(gate.cut());
        assert!(!gate.cut(), "one stall, reported once");
        let mut room = 0;
        let r = gate.forward(b"abc\r$OK", sink(&mut out, &mut room));
        assert_eq!(r, GateReport::default());
        let mut room = 100;
        let r = gate.forward(b" 9^XX\r$OK 3^22\r", sink(&mut out, &mut room));
        assert_eq!(r.recovered_after, Some(3 + 1 + 3 + 5));
        assert_eq!(&out[..], b"\r$OK 3^22\r");
    }

    #[test]
    fn a_stall_that_ends_in_the_same_call_reports_both() {
        let mut gate = RxGate::new();
        let mut out = heapless::Vec::<u8, 128>::new();
        let mut taken = 0;
        // Takes 3 bytes, then refuses one call, then takes everything.
        let r = gate.forward(b"$OKxyz\r$GO^00\r", |b: &[u8]| {
            taken += 1;
            let n = match taken {
                1 => 3,
                2 => 0,
                _ => b.len(),
            };
            out.extend_from_slice(&b[..n]).unwrap();
            n
        });
        // The refused call was for the closing CR itself, so the gate drops to the next CR.
        assert!(r.stall_started);
        assert_eq!(r.recovered_after, Some(3 + 1 + 6));
        assert_eq!(&out[..], b"$OK\r");
    }
}
