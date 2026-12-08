//! Bounded event queue (design D10): drop-oldest, counted, with sequence numbers.
use super::types::{Event, EventKind, EVENT_QUEUE_CAP};

#[derive(Debug, Default)]
pub(crate) struct EventQueue {
    queue: heapless::Deque<Event, EVENT_QUEUE_CAP>,
    /// Sequence number of the last event emitted (0 before the first).
    seq: u32,
    dropped: u32,
}

impl EventQueue {
    pub(crate) fn push(&mut self, at_ms: u64, kind: EventKind) {
        self.seq = self.seq.wrapping_add(1);
        if self.queue.is_full() {
            self.queue.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        // Cannot fail: one slot was freed above if the queue was full.
        let _ = self.queue.push_back(Event {
            seq: self.seq,
            at_ms,
            kind,
        });
    }

    pub(crate) fn pop(&mut self) -> Option<Event> {
        self.queue.pop_front()
    }

    pub(crate) fn seq(&self) -> u32 {
        self.seq
    }

    pub(crate) fn dropped(&self) -> u32 {
        self.dropped
    }
}
