//! Received messages to readings (design D4): the topic match, the retained drop, and the
//! hand-off cells with their rev-tagged writes.
//!
//! [`ReadingCells`] is the volatile interface to the meter input: the latest reading per
//! [`Quantity`], RAM only, readable from either core. The MQTT task writes through [`dispatch`];
//! the settings applier calls [`ReadingCells::settings_changed`] in every task state.
//!
//! **Rev.** A session takes [`ReadingCells::rev`] when it starts and tags every write with it. A
//! settings change bumps the rev and clears every cell in one critical section, so an old session
//! that is still running cannot refill a cell between the clear and its own end: its write finds
//! another rev and is dropped, in the same critical section as the write (I3).

use core::cell::RefCell;

use critical_section::Mutex;
use evse_core::measurement::{parse_raw, Quantity, RawReading};

/// What became of one received PUBLISH.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispatched {
    /// The reading of this quantity was replaced (by a value or by an error, I2).
    Stored(Quantity),
    /// The message matched a topic but came from a session that a settings change ended (I3).
    StaleSession,
    /// RETAIN = 1: a replay, never a reading (I1).
    RetainedDropped,
    /// No configured topic matches (I4).
    UnknownTopic,
}

/// Counters for the MQTT status. They wrap and are not cleared by a settings change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Readings stored, per [`Quantity::index`].
    pub stored: [u32; Quantity::COUNT],
    pub retained_dropped: u32,
    pub unknown_topic: u32,
    /// Inbound packets above the announced maximum (counted by the MQTT task).
    pub oversized: u32,
}

#[derive(Debug)]
struct Inner {
    rev: u32,
    readings: [Option<RawReading>; Quantity::COUNT],
    counters: Counters,
}

/// The latest reading per quantity, behind a critical section.
#[derive(Debug)]
pub struct ReadingCells {
    inner: Mutex<RefCell<Inner>>,
}

impl Default for ReadingCells {
    fn default() -> Self {
        Self::new()
    }
}

impl ReadingCells {
    pub const fn new() -> Self {
        ReadingCells {
            inner: Mutex::new(RefCell::new(Inner {
                rev: 0,
                readings: [None; Quantity::COUNT],
                counters: Counters {
                    stored: [0; Quantity::COUNT],
                    retained_dropped: 0,
                    unknown_topic: 0,
                    oversized: 0,
                },
            })),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        critical_section::with(|cs| f(&mut self.inner.borrow(cs).borrow_mut()))
    }

    /// The rev a session started now must tag its writes with.
    pub fn rev(&self) -> u32 {
        self.with(|i| i.rev)
    }

    /// New settings were stored: clear every reading and bump the rev, atomically. Returns the
    /// new rev. Called by the applier whatever the task is doing, `yielded` included.
    pub fn settings_changed(&self) -> u32 {
        self.with(|i| {
            i.readings = [None; Quantity::COUNT];
            i.rev = i.rev.wrapping_add(1);
            i.rev
        })
    }

    /// The latest reading of `quantity`, or `None` when nothing arrived since boot or since the
    /// last settings change.
    pub fn read(&self, quantity: Quantity) -> Option<RawReading> {
        self.with(|i| i.readings[quantity.index()])
    }

    /// Counts one inbound packet above the announced maximum, in the same critical section
    /// as the other counters.
    pub fn count_oversized(&self) {
        self.count(|c| c.oversized = c.oversized.wrapping_add(1));
    }

    pub fn counters(&self) -> Counters {
        self.with(|i| i.counters)
    }

    /// Stores `reading` unless `session_rev` is no longer current. The receive time never goes
    /// below the previous reading's (I5).
    fn store(&self, session_rev: u32, quantity: Quantity, mut reading: RawReading) -> bool {
        self.with(|i| {
            if i.rev != session_rev {
                return false;
            }
            let slot = &mut i.readings[quantity.index()];
            if let Some(previous) = slot {
                reading.received_at_ms = reading.received_at_ms.max(previous.received_at_ms);
            }
            *slot = Some(reading);
            let count = &mut i.counters.stored[quantity.index()];
            *count = count.wrapping_add(1);
            true
        })
    }

    fn count(&self, bump: impl FnOnce(&mut Counters)) {
        self.with(|i| bump(&mut i.counters));
    }
}

/// Handles one received PUBLISH of a session started at `session_rev`. `topics` is the
/// configured list; topics are matched exactly (wildcards are refused at validation, I4). A
/// topic that matches none is counted as `unknown_topic` even when retained.
/// `now_ms` is the monotonic time at which the PUBLISH was decoded.
pub fn dispatch(
    cells: &ReadingCells,
    session_rev: u32,
    topics: &[(&str, Quantity)],
    topic: &str,
    payload: &[u8],
    retain: bool,
    now_ms: u64,
) -> Dispatched {
    let Some(&(_, quantity)) = topics.iter().find(|(t, _)| *t == topic) else {
        cells.count(|c| c.unknown_topic = c.unknown_topic.wrapping_add(1));
        return Dispatched::UnknownTopic;
    };
    if retain {
        cells.count(|c| c.retained_dropped = c.retained_dropped.wrapping_add(1));
        return Dispatched::RetainedDropped;
    }
    let reading = RawReading {
        value_milli: parse_raw(payload),
        received_at_ms: now_ms,
    };
    if cells.store(session_rev, quantity, reading) {
        Dispatched::Stored(quantity)
    } else {
        Dispatched::StaleSession
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mqtt::reconnect::Reconnect;
    use evse_core::measurement::PayloadError;
    use proptest::prelude::*;

    const TOPICS: [(&str, Quantity); 3] = [
        ("meter/power", Quantity::GridPower),
        ("meter/l1", Quantity::GridCurrentL1),
        ("meter/volts", Quantity::GridVoltage),
    ];

    fn send(cells: &ReadingCells, topic: &str, payload: &str, retain: bool, at: u64) -> Dispatched {
        dispatch(
            cells,
            cells.rev(),
            &TOPICS,
            topic,
            payload.as_bytes(),
            retain,
            at,
        )
    }

    #[test]
    fn scenario_retained_value_at_subscription() {
        let cells = ReadingCells::new();
        let out = send(&cells, "meter/power", "5000", true, 10);
        assert_eq!(out, Dispatched::RetainedDropped);
        assert_eq!(cells.read(Quantity::GridPower), None);
        assert_eq!(cells.counters().retained_dropped, 1);
    }

    #[test]
    fn scenario_live_value_after_a_retained_one() {
        let cells = ReadingCells::new();
        send(&cells, "meter/power", "5000", true, 10);
        let out = send(&cells, "meter/power", "4200", false, 20);
        assert_eq!(out, Dispatched::Stored(Quantity::GridPower));
        assert_eq!(
            cells.read(Quantity::GridPower),
            Some(RawReading {
                value_milli: Ok(4_200_000),
                received_at_ms: 20
            })
        );
    }

    #[test]
    fn scenario_error_after_a_value() {
        let cells = ReadingCells::new();
        send(&cells, "meter/l1", "12", false, 10);
        send(&cells, "meter/l1", "unknown", false, 20);
        let r = cells.read(Quantity::GridCurrentL1).unwrap();
        assert_eq!(r.value_milli, Err(PayloadError::NotANumber));
        assert_eq!(r.received_at_ms, 20);
    }

    #[test]
    fn scenario_topic_moved() {
        let cells = ReadingCells::new();
        send(&cells, "meter/l1", "12", false, 10);
        assert_eq!(
            cells.read(Quantity::GridCurrentL1).unwrap().value_milli,
            Ok(12_000)
        );
        cells.settings_changed();
        assert_eq!(cells.read(Quantity::GridCurrentL1), None);
    }

    #[test]
    fn scenario_settings_stored_during_an_upload() {
        let cells = ReadingCells::new();
        let mut policy = Reconnect::new();
        let session_rev = cells.rev();
        policy.connected(0);
        dispatch(&cells, session_rev, &TOPICS, "meter/l1", b"12", false, 10);
        policy.yield_to_upload();
        // The store runs while the task is yielded: the cell is empty at once.
        cells.settings_changed();
        assert_eq!(cells.read(Quantity::GridCurrentL1), None);
        // The aborted session's last in-flight message cannot refill it.
        let late = dispatch(&cells, session_rev, &TOPICS, "meter/l1", b"13", false, 20);
        assert_eq!(late, Dispatched::StaleSession);
        assert_eq!(cells.read(Quantity::GridCurrentL1), None);
        // After the resume, a session with the new rev fills it.
        policy.resume(30);
        let live = dispatch(&cells, cells.rev(), &TOPICS, "meter/l1", b"14", false, 40);
        assert_eq!(live, Dispatched::Stored(Quantity::GridCurrentL1));
    }

    #[test]
    fn unknown_topic_is_dropped_and_counted() {
        let cells = ReadingCells::new();
        assert_eq!(
            send(&cells, "other", "1", false, 1),
            Dispatched::UnknownTopic
        );
        // A prefix or a wildcard-looking name is not a match either.
        assert_eq!(
            send(&cells, "meter/#", "1", false, 2),
            Dispatched::UnknownTopic
        );
        assert_eq!(
            send(&cells, "meter/power/", "1", false, 3),
            Dispatched::UnknownTopic
        );
        assert_eq!(cells.counters().unknown_topic, 3);
        assert!(Quantity::ALL.iter().all(|q| cells.read(*q).is_none()));
    }

    #[test]
    fn received_time_never_decreases() {
        let cells = ReadingCells::new();
        send(&cells, "meter/power", "1", false, 50);
        send(&cells, "meter/power", "2", false, 40);
        let r = cells.read(Quantity::GridPower).unwrap();
        assert_eq!((r.value_milli, r.received_at_ms), (Ok(2_000), 50));
    }

    #[test]
    fn stored_counts_per_quantity_survive_a_settings_change() {
        let cells = ReadingCells::new();
        send(&cells, "meter/power", "1", false, 1);
        send(&cells, "meter/power", "2", false, 2);
        send(&cells, "meter/l1", "bad", false, 3);
        cells.settings_changed();
        let c = cells.counters();
        assert_eq!(c.stored[Quantity::GridPower.index()], 2);
        assert_eq!(c.stored[Quantity::GridCurrentL1.index()], 1);
    }

    #[derive(Clone, Debug)]
    enum Op {
        /// A session starts and takes the current rev (when the policy allows an attempt).
        StartSession,
        /// A message is decoded now by a session started `back` sessions ago.
        Prepare {
            back: usize,
            topic: usize,
        },
        /// One prepared message reaches the cells (possibly long after it was decoded).
        Deliver {
            which: usize,
        },
        SettingsChanged,
        Yield,
        Resume,
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            2 => Just(Op::StartSession),
            4 => (0usize..4, 0usize..4).prop_map(|(back, topic)| Op::Prepare { back, topic }),
            4 => (0usize..8).prop_map(|which| Op::Deliver { which }),
            2 => Just(Op::SettingsChanged),
            1 => Just(Op::Yield),
            1 => Just(Op::Resume),
        ]
    }

    proptest! {
        /// I3 with F3: whatever the order of messages, settings changes, yields and resumes, no
        /// reading received before the last change is ever reported, and nothing starts a
        /// session while yielded.
        #[test]
        fn no_reading_older_than_the_last_settings_change(ops in proptest::collection::vec(op(), 1..80)) {
            let cells = ReadingCells::new();
            let mut policy = Reconnect::new();
            let mut sessions = std::vec![cells.rev()];
            let mut pending: std::vec::Vec<(u32, usize, u64)> = std::vec![];
            let mut now = 1u64;
            let mut last_change = 0u64;
            for op in ops {
                now += 1;
                match op {
                    Op::StartSession => {
                        if policy.may_attempt(now) {
                            sessions.push(cells.rev());
                        } else {
                            prop_assert!(policy.is_yielded() || policy.next_attempt_at().is_some());
                        }
                    }
                    Op::Prepare { back, topic } => {
                        let rev = sessions[sessions.len().saturating_sub(1 + back)];
                        pending.push((rev, topic, now));
                    }
                    Op::Deliver { which } => {
                        if !pending.is_empty() {
                            let (rev, topic, at) = pending.remove(which % pending.len());
                            let (name, _) = TOPICS[topic % TOPICS.len()];
                            dispatch(&cells, rev, &TOPICS, name, b"1", false, at);
                        }
                    }
                    Op::SettingsChanged => {
                        cells.settings_changed();
                        policy.settings_changed(now);
                        last_change = now;
                    }
                    Op::Yield => policy.yield_to_upload(),
                    Op::Resume => {
                        let (yielded, before) = (policy.is_yielded(), policy.next_attempt_at());
                        policy.resume(now);
                        if !yielded {
                            prop_assert_eq!(policy.next_attempt_at(), before);
                        }
                    }
                }
                if policy.is_yielded() {
                    prop_assert_eq!(policy.next_attempt_at(), None);
                }
                for q in Quantity::ALL {
                    if let Some(r) = cells.read(q) {
                        prop_assert!(r.received_at_ms > last_change, "{q:?} {r:?} <= {last_change}");
                    }
                }
            }
        }
    }
}
