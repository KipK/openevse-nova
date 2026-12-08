use super::types::LinkEvent;

/// Capacity of the event queue (design D2).
pub const EVENT_QUEUE_CAP: usize = 16;

/// Bounded FIFO. On overflow the oldest event is dropped: the newest edges matter most
/// and the snapshot carries the state anyway.
#[derive(Debug, Default)]
pub(crate) struct EventQueue {
    queue: heapless::Deque<LinkEvent, EVENT_QUEUE_CAP>,
    dropped: u32,
}

impl EventQueue {
    pub(crate) fn push(&mut self, event: LinkEvent) {
        if self.queue.is_full() {
            self.queue.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        // Cannot fail: one slot was freed above if the queue was full.
        let _ = self.queue.push_back(event);
    }

    pub(crate) fn pop(&mut self) -> Option<LinkEvent> {
        self.queue.pop_front()
    }

    pub(crate) fn dropped(&self) -> u32 {
        self.dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_keeps_the_newest_events() {
        let mut q = EventQueue::default();
        for generation in 0..40u32 {
            q.push(LinkEvent::Synced { generation });
        }
        assert_eq!(q.dropped(), 40 - EVENT_QUEUE_CAP as u32);
        let mut kept = heapless::Vec::<u32, 40>::new();
        while let Some(LinkEvent::Synced { generation }) = q.pop() {
            kept.push(generation).unwrap();
        }
        let expected: heapless::Vec<u32, 40> = (24..40).collect();
        assert_eq!(kept, expected);
    }
}
