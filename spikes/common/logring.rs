//! Fixed-size in-RAM log ring shared by both M0 spikes (`#[path]`-included, `core` only).
//!
//! Records are single lines, numbered 1, 2, 3 ... in push order. When the byte budget is full the
//! oldest whole lines are dropped; their numbers are simply gone (readers see a gap). Nothing here
//! allocates, blocks or grows. Host self-check: `rustc --edition 2021 --test logring.rs -o /tmp/lr && /tmp/lr`.
#![allow(dead_code)]

/// Longest stored line in bytes; longer ones are cut (on a char boundary).
pub const MAX_LINE: usize = 320;
const HDR: usize = 2; // u16 LE length in front of every record

pub struct LogRing<const N: usize> {
    buf: [u8; N],
    /// Offset of the oldest record.
    head: usize,
    used: usize,
    /// Sequence number of the oldest record (meaningful when `used > 0`).
    first_seq: u32,
    /// Sequence number the next pushed line gets.
    next_seq: u32,
}

impl<const N: usize> Default for LogRing<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> LogRing<N> {
    pub const fn new() -> Self {
        Self {
            buf: [0; N],
            head: 0,
            used: 0,
            first_seq: 1,
            next_seq: 1,
        }
    }

    /// Sequence number of the newest line (0 when nothing was ever pushed).
    pub fn last_seq(&self) -> u32 {
        self.next_seq - 1
    }

    /// Sequence number of the oldest retained line (`last_seq() + 1` when empty).
    pub fn first_seq(&self) -> u32 {
        if self.used == 0 {
            self.next_seq
        } else {
            self.first_seq
        }
    }

    fn get(&self, off: usize) -> u8 {
        self.buf[off % N]
    }

    fn rec_len(&self, off: usize) -> usize {
        u16::from_le_bytes([self.get(off), self.get(off + 1)]) as usize
    }

    /// Append one line (CR/LF inside become spaces). Evicts the oldest lines to make room.
    pub fn push(&mut self, line: &str) -> u32 {
        let mut n = line.len().min(MAX_LINE).min(N - HDR);
        while !line.is_char_boundary(n) {
            n -= 1;
        }
        let need = HDR + n;
        while N - self.used < need {
            let len = self.rec_len(self.head);
            self.head = (self.head + HDR + len) % N;
            self.used -= HDR + len;
            self.first_seq += 1;
        }
        if self.used == 0 {
            self.head = 0;
            self.first_seq = self.next_seq;
        }
        let mut at = (self.head + self.used) % N;
        for b in (n as u16).to_le_bytes() {
            self.buf[at] = b;
            at = (at + 1) % N;
        }
        for &b in &line.as_bytes()[..n] {
            self.buf[at] = if b == b'\r' || b == b'\n' { b' ' } else { b };
            at = (at + 1) % N;
        }
        self.used += need;
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        seq
    }

    /// The oldest line with sequence number greater than `after`, copied into `out`
    /// (cut to `out.len()`): `(seq, bytes copied)`. `None` when there is none.
    /// Callers detect lost lines when `seq > after + 1`.
    pub fn next_after(&self, after: u32, out: &mut [u8]) -> Option<(u32, usize)> {
        let first = self.first_seq();
        let want = after.checked_add(1)?.max(first);
        if self.used == 0 || want >= self.next_seq {
            return None;
        }
        let mut off = self.head;
        for _ in first..want {
            off = (off + HDR + self.rec_len(off)) % N;
        }
        let len = self.rec_len(off);
        let n = len.min(out.len());
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = self.get(off + HDR + i);
        }
        Some((want, n))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(r: &LogRing<64>, after: u32) -> Vec<(u32, String)> {
        let mut out = Vec::new();
        let mut cur = after;
        let mut b = [0u8; MAX_LINE];
        while let Some((s, n)) = r.next_after(cur, &mut b) {
            out.push((s, String::from_utf8(b[..n].to_vec()).unwrap()));
            cur = s;
        }
        out
    }

    #[test]
    fn keeps_order_and_numbers() {
        let mut r = LogRing::<64>::new();
        assert_eq!(r.last_seq(), 0);
        assert_eq!(r.push("a"), 1);
        assert_eq!(r.push("b\r\nc"), 2);
        assert_eq!(all(&r, 0), vec![(1, "a".into()), (2, "b  c".into())]);
        assert_eq!(all(&r, 1), vec![(2, "b  c".into())]);
        assert!(all(&r, 2).is_empty());
        assert!(all(&r, u32::MAX).is_empty());
    }

    #[test]
    fn evicts_oldest_and_reports_first() {
        let mut r = LogRing::<64>::new();
        for i in 0..40 {
            r.push(&format!("line{i:02}")); // 8 bytes per record
        }
        assert_eq!(r.last_seq(), 40);
        let got = all(&r, 0);
        assert_eq!(got.len(), 8);
        assert_eq!(got[0], (33, "line32".into()));
        assert_eq!(r.first_seq(), 33);
        assert_eq!(all(&r, 36).len(), 4);
    }

    #[test]
    fn wraps_around_and_cuts_on_char_boundary() {
        let mut r = LogRing::<64>::new();
        for i in 0..100 {
            r.push(&format!("x{i}-{}", "y".repeat(i % 9)));
        }
        let got = all(&r, 0);
        assert_eq!(got.last().unwrap().0, 100);
        for (s, l) in &got {
            assert!(l.starts_with(&format!("x{}-", s - 1)), "{s} {l}");
        }
        let mut r = LogRing::<64>::new();
        r.push(&"é".repeat(MAX_LINE)); // cut to 62 (= N - HDR) bytes: even, boundary-safe
        let got = all(&r, 0);
        assert!(got[0].1.len() <= 62 && got[0].1.chars().all(|c| c == 'é'));
    }
}
