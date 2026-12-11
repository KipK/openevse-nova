//! The write bound of one HTTP response or WebSocket message (change `m1-firmware-integration`,
//! spec `http-server` "Slow peers are cut off", design D12, task 5.10): the clock the firmware's
//! socket writer (`http_socket.rs`) runs every write and flush against. Time is injected (ms).
//!
//! The first write of a response arms a deadline `FIRST_CHUNK_BOUND_MS` (2 s) away. Every
//! `WRITE_CHUNK_BYTES` the socket takes re-arms it `CHUNK_BOUND_MS` (4 s) away, never past
//! `RESPONSE_CAP_MS` (30 s) after the first write, and the flush that ends the response clears it.
//! So a response under one chunk (every API answer but the state document, a reset's 202, a
//! WebSocket message under 1 KB) has one 2 s bound from its first write; a longer one (a UI bundle,
//! a state message over 1 KB, whose first kilobyte goes into the empty transmit buffer at once) must
//! make a chunk of progress every 4 s and end within 30 s. Why 4 s after the first kilobyte:
//! smoltcp's minimum retransmission timeout is 1 s and doubles on each retransmission
//! (`RTTE_MIN_RTO`, smoltcp 0.13/0.14 `socket/tcp.rs`), so one lost segment whose retransmission is
//! lost too stalls a body 1 s + 2 s = 3 s, on real Wi-Fi as on esp-emu, and a 2 s bound would cut
//! it. A reader that stalls or drips under 256 B/s is cut within 4 s of its last full chunk, and no
//! peer holds a connection task for longer than 30 s per response (safety review of 5.10). A
//! whole-response 2 s bound would cut a 60 to 80 KB bundle on a link that acknowledges 1 KB per
//! round trip (80 KB in 2 s needs one under 25 ms). Nothing on the read side touches the clock
//! (task 5.8: a peer sending frames cannot reset it).

/// Spec `http-server`: a response's first kilobyte, so a shorter response as a whole.
pub const FIRST_CHUNK_BOUND_MS: u64 = 2_000;
/// Spec `http-server`: each further kilobyte (two lost transmissions of a segment: 1 s + 2 s).
pub const CHUNK_BOUND_MS: u64 = 4_000;
/// Spec `http-server`: no response takes longer than this from its first write, re-arms or not.
pub const RESPONSE_CAP_MS: u64 = 30_000;
/// The progress that re-arms the bound: the firmware's TCP transmit buffer, so a re-arm means the
/// peer acknowledged about one buffer's worth.
pub const WRITE_CHUNK_BYTES: usize = 1024;

/// Unarmed is `u64::MAX` rather than an `Option`, the first write's time is the low 32 bits
/// (wrapping: a response is never 49 days long), and "re-armed" is the top bit of the byte count:
/// this sits in each of the nine HTTP connection futures, which are statics, and the classic chip's
/// main stack is what is left of DRAM after them (design D14), so it stays 16 bytes.
#[derive(Debug)]
pub struct WriteBound {
    /// When the running deadline was armed (the first write, or the last full chunk).
    armed_ms: u64,
    /// Bytes taken since then (under `WRITE_CHUNK_BYTES`), and `REARMED` once a chunk was taken.
    since_armed: u32,
    /// Low 32 bits of the first write's time.
    first_ms: u32,
}

const _: () = assert!(core::mem::size_of::<WriteBound>() == 16);

const UNARMED: u64 = u64::MAX;
const CHUNK: u32 = WRITE_CHUNK_BYTES as u32;
const REARMED: u32 = 1 << 31;

impl Default for WriteBound {
    fn default() -> Self {
        Self::new()
    }
}

impl WriteBound {
    pub const fn new() -> Self {
        WriteBound {
            armed_ms: UNARMED,
            since_armed: 0,
            first_ms: 0,
        }
    }

    fn arm(&mut self, now_ms: u64) {
        if self.armed_ms == UNARMED {
            self.first_ms = now_ms as u32;
        }
        self.armed_ms = now_ms;
    }

    /// The deadline of a write or flush starting at `now_ms`; the response's first write arms it.
    pub fn deadline_ms(&mut self, now_ms: u64) -> u64 {
        if self.armed_ms == UNARMED {
            self.arm(now_ms);
        }
        let started = self.started_at_ms().unwrap_or(self.armed_ms);
        self.armed_ms
            .saturating_add(self.bound_ms())
            .min(started.saturating_add(RESPONSE_CAP_MS))
    }

    /// The bound of the running deadline: 2 s for the first kilobyte, 4 s for each further one.
    pub fn bound_ms(&self) -> u64 {
        if self.since_armed & REARMED == 0 {
            FIRST_CHUNK_BOUND_MS
        } else {
            CHUNK_BOUND_MS
        }
    }

    /// When the running deadline was armed (for the log line of a missed one).
    pub fn armed_at_ms(&self) -> Option<u64> {
        (self.armed_ms != UNARMED).then_some(self.armed_ms)
    }

    /// When the response's first write was (for the log line of a missed one).
    pub fn started_at_ms(&self) -> Option<u64> {
        let armed = self.armed_at_ms()?;
        let since_first = (armed as u32).wrapping_sub(self.first_ms);
        Some(armed.saturating_sub(u64::from(since_first)))
    }

    /// The socket took `bytes` more of the response at `now_ms` (after `deadline_ms`).
    pub fn written(&mut self, bytes: usize, now_ms: u64) {
        let bytes = u32::try_from(bytes).unwrap_or(u32::MAX);
        let taken = (self.since_armed & !REARMED).saturating_add(bytes);
        if taken >= CHUNK {
            // The bytes past the kilobyte boundary count toward the next one (safety review 2 of
            // 5.10: dropping them was stricter than "each further kilobyte within 4 s"). A write
            // over one kilobyte re-arms once; the socket's 1 KB transmit buffer never takes more.
            self.since_armed = REARMED | (taken - CHUNK).min(CHUNK - 1);
            self.arm(now_ms);
        } else {
            self.since_armed = (self.since_armed & REARMED) | taken;
        }
    }

    /// The response was flushed: the next write starts a new one.
    pub fn flushed(&mut self) {
        *self = WriteBound::new();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Writes `bytes` from 0 ms in pieces of `piece`, one every `gap_ms`, then flushes (the peer
    /// acknowledges the rest `gap_ms` later): `Ok(time the flush ended)`, or `Err(time the
    /// deadline cut the response)`.
    fn drip(bytes: usize, piece: usize, gap_ms: u64) -> Result<u64, u64> {
        let mut bound = WriteBound::new();
        let mut now = 0;
        let mut left = bytes;
        while left > 0 {
            let deadline = bound.deadline_ms(now);
            if now + gap_ms > deadline {
                return Err(deadline);
            }
            now += gap_ms;
            let n = piece.min(left);
            bound.written(n, now);
            left -= n;
        }
        let deadline = bound.deadline_ms(now);
        if now + gap_ms > deadline {
            return Err(deadline);
        }
        bound.flushed();
        Ok(now + gap_ms)
    }

    #[test]
    fn a_response_under_one_chunk_has_one_bound_from_its_first_write() {
        let mut bound = WriteBound::new();
        assert_eq!(bound.deadline_ms(10_000), 12_000);
        bound.written(1023, 11_900);
        assert_eq!(
            bound.deadline_ms(11_900),
            12_000,
            "progress under a chunk re-arms nothing"
        );
        assert_eq!(bound.armed_at_ms(), Some(10_000));
        assert_eq!(bound.started_at_ms(), Some(10_000));
        // A reset's 202 (about 150 B) that the peer never acknowledges: cut 2 s after its write.
        assert_eq!(drip(150, 150, 2_001), Err(2_000));
    }

    #[test]
    fn a_slow_link_keeps_the_largest_asset_and_a_drip_is_cut() {
        // 80 KB, 1 KB acknowledged every 300 ms (esp-emu's link is about this): 24.3 s, kept.
        assert_eq!(drip(80 * 1024, 1024, 300), Ok(81 * 300));
        // The same at 100 B every 400 ms (250 B/s: a chunk takes 4.4 s): cut.
        assert!(drip(80 * 1024, 100, 400).is_err());
    }

    #[test]
    fn scenario_a_segment_lost_twice_does_not_cut_a_body() {
        // The transmit buffer is empty at the start: the first kilobyte goes in at once.
        let mut bound = WriteBound::new();
        assert_eq!(bound.deadline_ms(0), 2_000);
        bound.written(1024, 0);
        assert_eq!(bound.bound_ms(), CHUNK_BOUND_MS);
        // A segment lost, and its retransmission (1 s) lost too: acknowledged after 1 + 2 s.
        bound.written(1024, 3_100);
        assert_eq!(bound.deadline_ms(3_100), 7_100);
        // The same stall before the first kilobyte is in is cut at 2 s (a short answer).
        assert_eq!(drip(150, 150, 3_100), Err(2_000));
    }

    #[test]
    fn scenario_no_response_outlasts_the_cap() {
        // 1 KB every 1.9 s keeps every chunk on time, but 80 KB would take 152 s: cut at 30 s.
        assert_eq!(drip(80 * 1024, 1024, 1_900), Err(RESPONSE_CAP_MS));
        // The first kilobyte at once, then 1 KB every 3.9 s: on time each, cut at 30 s.
        let mut bound = WriteBound::new();
        bound.deadline_ms(0);
        bound.written(1024, 0);
        let mut now = 0;
        while now + 3_900 <= bound.deadline_ms(now) {
            now += 3_900;
            bound.written(1024, now);
        }
        assert_eq!(bound.deadline_ms(now), RESPONSE_CAP_MS);
        // Near the cap the per-chunk deadline is the cap, not 4 s after the last chunk.
        let mut bound = WriteBound::new();
        bound.deadline_ms(5_000);
        bound.written(1024, 34_000);
        assert_eq!(bound.deadline_ms(34_000), 35_000);
        assert_eq!(bound.armed_at_ms(), Some(34_000));
        assert_eq!(bound.started_at_ms(), Some(5_000));
    }

    #[test]
    fn the_cap_survives_the_32_bit_wrap_of_the_start() {
        let start = u64::from(u32::MAX) - 500;
        let mut bound = WriteBound::new();
        assert_eq!(bound.deadline_ms(start), start + 2_000);
        bound.written(1024, start + 1_000);
        assert_eq!(bound.started_at_ms(), Some(start));
        assert_eq!(bound.deadline_ms(start + 1_000), start + 5_000);
    }

    #[test]
    fn a_stall_inside_a_chunk_is_cut_four_seconds_after_the_last_full_chunk() {
        let mut bound = WriteBound::new();
        bound.deadline_ms(0);
        bound.written(1024, 700);
        bound.written(500, 900);
        assert_eq!(bound.armed_at_ms(), Some(700));
        assert_eq!(bound.deadline_ms(5_000), 4_700);
    }

    #[test]
    fn the_bytes_past_a_kilobyte_boundary_count_toward_the_next() {
        let mut bound = WriteBound::new();
        bound.deadline_ms(0);
        bound.written(1024, 0);
        bound.written(1000, 3_000);
        // 2,000 B past the first kilobyte: the second is in, 976 B of the third.
        bound.written(1000, 3_900);
        assert_eq!(bound.deadline_ms(3_900), 7_900);
        // 48 B more complete the third kilobyte.
        bound.written(100, 7_800);
        assert_eq!(bound.deadline_ms(7_800), 11_800);
    }

    #[test]
    fn a_flush_clears_the_bound() {
        let mut bound = WriteBound::new();
        bound.deadline_ms(0);
        bound.written(900, 100);
        bound.flushed();
        assert_eq!(bound.armed_at_ms(), None);
        assert_eq!(bound.deadline_ms(60_000), 62_000);
        bound.written(200, 60_100);
        assert_eq!(
            bound.deadline_ms(60_100),
            62_000,
            "the earlier response's bytes do not count"
        );
    }

    proptest! {
        /// Bounded hold: whatever the peer does, a response of `bytes` is written and flushed or
        /// cut within 2 s for its first chunk and 4 s for each further one and the final flush,
        /// and never after 30 s.
        #[test]
        fn a_response_is_held_at_most_its_chunk_bounds_and_thirty_seconds(
            bytes in 1usize..100_000,
            piece in 1usize..3_000,
            gap_ms in 0u64..3_000,
        ) {
            let chunks = bytes.div_ceil(WRITE_CHUNK_BYTES) as u64;
            let (Ok(held) | Err(held)) = drip(bytes, piece, gap_ms);
            prop_assert!(
                held <= FIRST_CHUNK_BOUND_MS + chunks * CHUNK_BOUND_MS,
                "held {} ms for {} chunks", held, chunks
            );
            prop_assert!(held <= RESPONSE_CAP_MS, "held {} ms", held);
        }

        /// A reader that takes each further kilobyte within 4 s of the one before, however its
        /// reads straddle the kilobyte boundaries, is only ever cut by the 30 s cap. The first
        /// kilobyte goes into the empty transmit buffer at once; each read takes 1 B to 1 KB (the
        /// transmit buffer). The reader is followed while it keeps that rate by the spec's own
        /// count (bytes since the start, boundaries every 1,024 B), and the bound must not cut it.
        #[test]
        fn a_reader_taking_a_kilobyte_per_four_seconds_is_cut_only_at_the_cap(
            reads in proptest::collection::vec((1usize..=WRITE_CHUNK_BYTES, 0u64..=2_000), 1..100),
        ) {
            let mut bound = WriteBound::new();
            let mut now = 0;
            bound.deadline_ms(now);
            bound.written(WRITE_CHUNK_BYTES, now);
            let (mut taken, mut next_boundary, mut boundary_ms) = (WRITE_CHUNK_BYTES, 2 * WRITE_CHUNK_BYTES, 0);
            for (bytes, gap_ms) in reads {
                let at = now + gap_ms;
                if at > boundary_ms + CHUNK_BOUND_MS {
                    break; // the reader fell under a kilobyte per 4 s: it may be cut
                }
                let deadline = bound.deadline_ms(now);
                if at > deadline {
                    prop_assert_eq!(deadline, RESPONSE_CAP_MS, "cut at {} ms", deadline);
                    break;
                }
                now = at;
                bound.written(bytes, now);
                taken += bytes;
                while taken >= next_boundary {
                    next_boundary += WRITE_CHUNK_BYTES;
                    boundary_ms = now;
                }
            }
        }
    }
}
