//! The write bound of one HTTP response or WebSocket message (change `m1-firmware-integration`,
//! spec `http-server` "Slow peers are cut off", design D12, task 5.10): the clock the firmware's
//! socket writer (`http_socket.rs`) runs every write and flush against. Time is injected (ms).
//!
//! The first write of a response arms a deadline `WRITE_BOUND_MS` away. Every `WRITE_CHUNK_BYTES`
//! the socket takes re-arms it, and the flush that ends the response clears it. So a response
//! under one chunk (every API answer but the state document, every WebSocket message, a reset's
//! 202) has one 2 s bound from its first write, and a longer one (a UI bundle) must make a chunk of
//! progress every 2 s: a slow link keeps its connection, a reader that stalls or drips under
//! 512 B/s is cut within 2 s of its last full chunk. A whole-response bound would cut a 60 to 80 KB
//! bundle on a link that acknowledges 1 KB per round trip (80 KB in 2 s needs one under 25 ms).
//! Nothing on the read side touches the clock (task 5.8: a peer sending frames cannot reset it).

/// Spec `http-server`: 2 s per chunk, and for a shorter response as a whole.
pub const WRITE_BOUND_MS: u64 = 2_000;
/// The progress that re-arms the bound: the firmware's TCP transmit buffer, so a re-arm means the
/// peer acknowledged about one buffer's worth.
pub const WRITE_CHUNK_BYTES: usize = 1024;

/// Unarmed is `u64::MAX` rather than an `Option`: this sits in each of the nine HTTP connection
/// futures, which are statics, and the classic chip's main stack is what is left of DRAM after
/// them (design D14); an `Option<u64>` would add 8 B to each.
#[derive(Debug)]
pub struct WriteBound {
    deadline_ms: u64,
    since_armed: usize,
}

const UNARMED: u64 = u64::MAX;

impl Default for WriteBound {
    fn default() -> Self {
        Self::new()
    }
}

impl WriteBound {
    pub const fn new() -> Self {
        WriteBound {
            deadline_ms: UNARMED,
            since_armed: 0,
        }
    }

    /// The deadline of a write or flush starting at `now_ms`; the response's first write arms it.
    pub fn deadline_ms(&mut self, now_ms: u64) -> u64 {
        if self.deadline_ms == UNARMED {
            self.deadline_ms = now_ms.saturating_add(WRITE_BOUND_MS);
        }
        self.deadline_ms
    }

    /// When the running deadline was armed (for the log line of a missed one).
    pub fn armed_at_ms(&self) -> Option<u64> {
        (self.deadline_ms != UNARMED).then(|| self.deadline_ms.saturating_sub(WRITE_BOUND_MS))
    }

    /// The socket took `bytes` more of the response at `now_ms`.
    pub fn written(&mut self, bytes: usize, now_ms: u64) {
        self.since_armed = self.since_armed.saturating_add(bytes);
        if self.since_armed >= WRITE_CHUNK_BYTES {
            self.since_armed = 0;
            self.deadline_ms = now_ms.saturating_add(WRITE_BOUND_MS);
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

    /// Writes `bytes` from 0 ms in pieces of `piece`, one every `gap_ms`: `Ok(time the last piece
    /// went in)`, or `Err(time the deadline cut the response)`.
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
        Ok(now)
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
        // A reset's 202 (about 150 B) that the peer never acknowledges: cut 2 s after its write.
        assert_eq!(drip(150, 150, 2_001), Err(2_000));
    }

    #[test]
    fn a_slow_link_keeps_the_largest_asset_and_a_drip_is_cut() {
        // 80 KB, 1 KB acknowledged every 1.9 s (a long round trip): 152 s, never cut.
        assert_eq!(drip(80 * 1024, 1024, 1_900), Ok(80 * 1_900));
        // The same at 100 B every 200 ms (500 B/s: a chunk takes 2.2 s): cut.
        assert!(drip(80 * 1024, 100, 200).is_err());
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
        /// Bounded hold: whatever the peer does, a response of `bytes` is either written or cut
        /// within 2 s per started chunk.
        #[test]
        fn a_response_is_held_at_most_two_seconds_per_chunk(
            bytes in 1usize..100_000,
            piece in 1usize..3_000,
            gap_ms in 0u64..3_000,
        ) {
            let chunks = bytes.div_ceil(WRITE_CHUNK_BYTES) as u64;
            let (Ok(held) | Err(held)) = drip(bytes, piece, gap_ms);
            prop_assert!(held <= chunks * WRITE_BOUND_MS, "held {} ms for {} chunks", held, chunks);
        }
    }
}
