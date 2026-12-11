//! The write bound of one HTTP response or WebSocket message (change `m1-firmware-integration`,
//! spec `http-server` "Slow peers are cut off", design D12, task 5.10): the clock the firmware's
//! socket writer (`http_socket.rs`) runs every write and flush against. Time is injected (ms).
//!
//! The first write of a response arms a deadline `WRITE_BOUND_MS` away. Every `WRITE_CHUNK_BYTES`
//! the socket takes re-arms it, never past `RESPONSE_CAP_MS` after the first write, and the flush
//! that ends the response clears it. A response under one chunk (every API answer but the state
//! document, a reset's 202) has one 2 s bound from its first write. So does, within milliseconds, a
//! WebSocket message under 2 KB: each is flushed, so the 1 KB transmit buffer is empty when it
//! starts and its one re-arm comes as soon as its first kilobyte is in. A longer response (a UI
//! bundle) must make a chunk of progress every 2 s and end within 30 s: a slow link keeps its
//! connection, a reader that stalls or drips under 512 B/s is cut within 2 s of its last full
//! chunk, and no peer holds a connection task for longer than 30 s per response (safety review of
//! 5.10). A whole-response 2 s bound would cut a 60 to 80 KB bundle on a link that acknowledges
//! 1 KB per round trip (80 KB in 2 s needs one under 25 ms). Nothing on the read side touches the
//! clock (task 5.8: a peer sending frames cannot reset it).

/// Spec `http-server`: 2 s per chunk, and for a shorter response as a whole.
pub const WRITE_BOUND_MS: u64 = 2_000;
/// Spec `http-server`: no response takes longer than this from its first write, re-arms or not.
pub const RESPONSE_CAP_MS: u64 = 30_000;
/// The progress that re-arms the bound: the firmware's TCP transmit buffer, so a re-arm means the
/// peer acknowledged about one buffer's worth.
pub const WRITE_CHUNK_BYTES: usize = 1024;

/// Unarmed is `u64::MAX` rather than an `Option`, and the first write's time is the low 32 bits
/// (wrapping: a response is never 49 days long): this sits in each of the nine HTTP connection
/// futures, which are statics, and the classic chip's main stack is what is left of DRAM after
/// them (design D14), so it stays 16 bytes.
#[derive(Debug)]
pub struct WriteBound {
    /// When the running deadline was armed (the first write, or the last full chunk).
    armed_ms: u64,
    since_armed: u32,
    /// Low 32 bits of the first write's time.
    first_ms: u32,
}

const _: () = assert!(core::mem::size_of::<WriteBound>() == 16);

const UNARMED: u64 = u64::MAX;
const CHUNK: u32 = WRITE_CHUNK_BYTES as u32;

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
            .saturating_add(WRITE_BOUND_MS)
            .min(started.saturating_add(RESPONSE_CAP_MS))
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

    /// The socket took `bytes` more of the response at `now_ms`.
    pub fn written(&mut self, bytes: usize, now_ms: u64) {
        let bytes = u32::try_from(bytes).unwrap_or(u32::MAX);
        self.since_armed = self.since_armed.saturating_add(bytes);
        if self.since_armed >= CHUNK {
            self.since_armed = 0;
            self.arm(now_ms);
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
        // The same at 100 B every 200 ms (500 B/s: a chunk takes 2.2 s): cut.
        assert!(drip(80 * 1024, 100, 200).is_err());
    }

    #[test]
    fn scenario_no_response_outlasts_the_cap() {
        // 1 KB every 1.9 s keeps every chunk on time, but 80 KB would take 152 s: cut at 30 s.
        assert_eq!(drip(80 * 1024, 1024, 1_900), Err(RESPONSE_CAP_MS));
        // Near the cap the per-chunk deadline is the cap, not 2 s after the last chunk.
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
        assert_eq!(bound.deadline_ms(start + 1_000), start + 3_000);
    }

    #[test]
    fn a_stall_inside_a_chunk_is_cut_two_seconds_after_the_last_full_chunk() {
        let mut bound = WriteBound::new();
        bound.deadline_ms(0);
        bound.written(1024, 700);
        bound.written(500, 900);
        assert_eq!(bound.armed_at_ms(), Some(700));
        assert_eq!(bound.deadline_ms(5_000), 2_700);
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
        /// cut within 2 s per started chunk plus the final flush, and never after 30 s.
        #[test]
        fn a_response_is_held_at_most_two_seconds_per_chunk_and_thirty_in_all(
            bytes in 1usize..100_000,
            piece in 1usize..3_000,
            gap_ms in 0u64..3_000,
        ) {
            let chunks = bytes.div_ceil(WRITE_CHUNK_BYTES) as u64;
            let (Ok(held) | Err(held)) = drip(bytes, piece, gap_ms);
            prop_assert!(held <= (chunks + 1) * WRITE_BOUND_MS, "held {} ms for {} chunks", held, chunks);
            prop_assert!(held <= RESPONSE_CAP_MS, "held {} ms", held);
        }
    }
}
