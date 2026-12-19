//! Publication scheduler (design D8): what to publish under `<base>/`, and when.
//!
//! A topic is published when its value changed, at most once per [`MIN_INTERVAL_MS`], and again
//! [`REFRESH_MS`] after its last publication (I8). A null or stale number is not published; a
//! stale snapshot publishes `status` `unknown`. The caller feeds the values of the snapshot and
//! the meter that the state renderer reads, never a JSON render, and publishes what [`Scheduler::poll`]
//! returns, one message per call, until it returns `None`.

use core::fmt::Write;

use heapless::String;

use crate::state::{status_kind, EnergyView, Snapshot, SNAPSHOT_MAX_AGE_MS};

/// Least time between two publications of one topic (I8).
pub const MIN_INTERVAL_MS: u64 = 5_000;
/// A topic is published again this long after its last publication, changed or not.
pub const REFRESH_MS: u64 = 60_000;

/// A topic under `<base>/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    /// `status.kind`, retained.
    Status,
    CurrentMa,
    PowerW,
    SessionWh,
    TotalWh,
}

impl Topic {
    const COUNT: usize = 5;
    const ALL: [Topic; Topic::COUNT] = [
        Topic::Status,
        Topic::CurrentMa,
        Topic::PowerW,
        Topic::SessionWh,
        Topic::TotalWh,
    ];

    /// The name after `<base>/`.
    pub fn suffix(self) -> &'static str {
        match self {
            Topic::Status => "status",
            Topic::CurrentMa => "current_ma",
            Topic::PowerW => "power_w",
            Topic::SessionWh => "session_wh",
            Topic::TotalWh => "total_wh",
        }
    }

    /// Only `status` is retained: a stale number must never sit on the broker.
    pub fn retained(self) -> bool {
        self == Topic::Status
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// Longest payload: a decimal `i64`, or a status kind (`disconnected`).
pub type Payload = String<24>;

/// The state to publish, as the state renderer sees it.
#[derive(Clone, Copy, Debug)]
pub struct Observation<'a> {
    /// `status.kind`.
    pub status: &'a str,
    /// The snapshot is stale: `status` becomes `unknown` and no number is published.
    pub stale: bool,
    pub current_ma: Option<i64>,
    pub power_w: Option<i64>,
    pub session_wh: Option<i64>,
    pub total_wh: Option<i64>,
}

/// The observation of a published snapshot and the meter, as the state renderer reads them
/// (A26): the same staleness rule as `state_doc` (a snapshot older than [`SNAPSHOT_MAX_AGE_MS`]
/// is stale as a whole), and a value that is itself stale or never observed is `None`. Never a
/// JSON render.
pub fn observe(snapshot: &Snapshot, now_ms: u64, energy: &EnergyView) -> Observation<'static> {
    let state = &snapshot.state;
    let fresh = |v: Option<evse_core::charger::Value<i32>>| {
        v.filter(|v| !v.stale).map(|v| i64::from(v.value))
    };
    Observation {
        status: status_kind(state.status),
        stale: now_ms.saturating_sub(snapshot.read_at_ms) > SNAPSHOT_MAX_AGE_MS,
        current_ma: fresh(state.measured_current_ma),
        power_w: fresh(state.power_w),
        session_wh: i64::try_from(energy.session_wh).ok(),
        total_wh: i64::try_from(energy.total_wh).ok(),
    }
}

/// One message to publish, QoS 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Publication {
    pub topic: Topic,
    pub payload: Payload,
    pub retain: bool,
}

#[derive(Clone, Debug, Default)]
struct Last {
    /// A 64-bit FNV-1a digest of what was published (8 B instead of a 24 B string per topic, task
    /// 5.9); `None` after [`Scheduler::reset`] (nothing to compare with). A collision would only
    /// delay a changed value to the next refresh ([`REFRESH_MS`]).
    digest: Option<u64>,
    /// When it was last published, kept across a reset so I8 holds across sessions too.
    at_ms: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Scheduler {
    last: [Last; Topic::COUNT],
}

impl Scheduler {
    pub const fn new() -> Self {
        const EMPTY: Last = Last {
            digest: None,
            at_ms: None,
        };
        Scheduler {
            last: [EMPTY; Topic::COUNT],
        }
    }

    /// Forgets what was published, not when: a new session publishes every topic again as soon
    /// as its [`MIN_INTERVAL_MS`] window has passed, so I8 holds across sessions. Call it when a
    /// session is established.
    pub fn reset(&mut self) {
        for last in &mut self.last {
            last.digest = None;
        }
    }

    /// The next due message at `now_ms`, marked as published. Call again until `None`: a topic
    /// published here is not due again for [`MIN_INTERVAL_MS`]. If the publish then fails, the
    /// session ends and [`Scheduler::reset`] clears the marks.
    pub fn poll(&mut self, now_ms: u64, obs: &Observation<'_>) -> Option<Publication> {
        for topic in Topic::ALL {
            let Some(payload) = payload_of(topic, obs) else {
                continue;
            };
            let last = &mut self.last[topic.index()];
            let digest = digest_of(&payload);
            let due = match (last.at_ms, last.digest) {
                (None, _) => true,
                (Some(at), None) => now_ms.saturating_sub(at) >= MIN_INTERVAL_MS,
                (Some(at), Some(previous)) => {
                    let elapsed = now_ms.saturating_sub(at);
                    elapsed >= REFRESH_MS || (previous != digest && elapsed >= MIN_INTERVAL_MS)
                }
            };
            if due {
                *last = Last {
                    digest: Some(digest),
                    at_ms: Some(now_ms),
                };
                return Some(Publication {
                    topic,
                    payload,
                    retain: topic.retained(),
                });
            }
        }
        None
    }
}

/// FNV-1a, 64 bits, of the payload bytes.
fn digest_of(payload: &Payload) -> u64 {
    payload.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// `None` when the topic has nothing to say: a null number, or any number of a stale snapshot.
fn payload_of(topic: Topic, obs: &Observation<'_>) -> Option<Payload> {
    let number = match topic {
        Topic::Status => {
            let mut p = Payload::new();
            let kind = if obs.stale { "unknown" } else { obs.status };
            // A kind longer than the buffer is a bug of the caller; skip rather than truncate.
            return p.push_str(kind).ok().map(|()| p);
        }
        _ if obs.stale => return None,
        Topic::CurrentMa => obs.current_ma,
        Topic::PowerW => obs.power_w,
        Topic::SessionWh => obs.session_wh,
        Topic::TotalWh => obs.total_wh,
    }?;
    let mut p = Payload::new();
    write!(p, "{number}").ok()?;
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn observe_reads_the_snapshot_and_the_meter_with_the_state_documents_staleness_rule() {
        use evse_core::charger::{Charger, ChargerConfig, UserSettings, Value};
        let cfg = ChargerConfig::new(32_000);
        let mut snapshot = Snapshot::read(&Charger::new(cfg, UserSettings::defaults(&cfg)), 10_000);
        snapshot.state.measured_current_ma = Some(Value {
            value: 6_000,
            observed_at_ms: 10_000,
            stale: false,
        });
        snapshot.state.power_w = Some(Value {
            value: -5,
            observed_at_ms: 10_000,
            stale: true,
        });
        let energy = EnergyView {
            session_wh: 12,
            total_wh: u64::MAX,
            ..EnergyView::default()
        };
        let fresh = observe(&snapshot, 10_000 + SNAPSHOT_MAX_AGE_MS, &energy);
        assert!(!fresh.stale);
        assert_eq!(fresh.status, "unknown");
        assert_eq!(fresh.current_ma, Some(6_000));
        // A value flagged stale by core 1 is not published; a total beyond i64 is not either.
        assert_eq!(fresh.power_w, None);
        assert_eq!(fresh.session_wh, Some(12));
        assert_eq!(fresh.total_wh, None);
        assert!(observe(&snapshot, 10_001 + SNAPSHOT_MAX_AGE_MS, &energy).stale);
    }

    fn obs(current_ma: Option<i64>) -> Observation<'static> {
        Observation {
            status: "charging",
            stale: false,
            current_ma,
            power_w: None,
            session_wh: None,
            total_wh: None,
        }
    }

    fn drain(s: &mut Scheduler, now: u64, o: &Observation<'_>) -> std::vec::Vec<Publication> {
        core::iter::from_fn(|| s.poll(now, o)).collect()
    }

    #[test]
    fn scenario_fast_changing_current() {
        let mut s = Scheduler::new();
        let mut published = 0;
        for second in 0..60u64 {
            let o = obs(Some(6000 + second as i64));
            published += drain(&mut s, second * 1000, &o)
                .iter()
                .filter(|p| p.topic == Topic::CurrentMa)
                .count();
        }
        assert_eq!(published, 12);
    }

    #[test]
    fn scenario_stale_snapshot() {
        let mut s = Scheduler::new();
        let stale = Observation {
            stale: true,
            power_w: Some(1),
            ..obs(Some(6000))
        };
        let out = drain(&mut s, 0, &stale);
        assert_eq!(
            out,
            [Publication {
                topic: Topic::Status,
                payload: Payload::try_from("unknown").unwrap(),
                retain: true
            }]
        );
    }

    #[test]
    fn first_poll_publishes_every_present_topic_once_with_the_right_retain_flag() {
        let mut s = Scheduler::new();
        let o = Observation {
            power_w: Some(-1500),
            session_wh: Some(0),
            total_wh: Some(123_456),
            ..obs(Some(16_000))
        };
        let out = drain(&mut s, 0, &o);
        let seen: std::vec::Vec<_> = out
            .iter()
            .map(|p| (p.topic.suffix(), p.payload.as_str(), p.retain))
            .collect();
        assert_eq!(
            seen,
            [
                ("status", "charging", true),
                ("current_ma", "16000", false),
                ("power_w", "-1500", false),
                ("session_wh", "0", false),
                ("total_wh", "123456", false),
            ]
        );
        assert!(drain(&mut s, 1, &o).is_empty());
    }

    #[test]
    fn null_values_are_skipped_and_unchanged_values_wait_for_the_refresh() {
        let mut s = Scheduler::new();
        let o = obs(None);
        assert_eq!(drain(&mut s, 0, &o).len(), 1); // status only
        assert!(drain(&mut s, 59_999, &o).is_empty());
        assert_eq!(drain(&mut s, 60_000, &o).len(), 1);
        let o = obs(Some(1));
        let at = 60_000 + 5_000;
        let current = |s: &mut Scheduler, now| {
            drain(s, now, &o)
                .iter()
                .filter(|p| p.topic == Topic::CurrentMa)
                .count()
        };
        assert_eq!(current(&mut s, at), 1);
        assert_eq!(current(&mut s, at + 59_999), 0);
        assert_eq!(current(&mut s, at + 60_000), 1);
    }

    #[test]
    fn a_change_waits_for_the_minimum_interval() {
        let mut s = Scheduler::new();
        drain(&mut s, 1_000, &obs(Some(1)));
        assert!(drain(&mut s, 5_999, &obs(Some(2))).is_empty());
        assert_eq!(drain(&mut s, 6_000, &obs(Some(2))).len(), 1);
    }

    #[test]
    fn reset_publishes_everything_again() {
        let mut s = Scheduler::new();
        drain(&mut s, 0, &obs(Some(1)));
        s.reset();
        // I8 holds across sessions: nothing inside the 5000 ms window, everything after it.
        assert!(drain(&mut s, 4_999, &obs(Some(1))).is_empty());
        assert_eq!(drain(&mut s, 5_000, &obs(Some(1))).len(), 2);
    }

    proptest! {
        /// I8: no topic is published twice within 5000 ms, whatever the values and the polling.
        #[test]
        fn no_topic_twice_within_the_minimum_interval(
            steps in proptest::collection::vec((0u64..4_000, 0i64..3, any::<bool>(), any::<bool>(), 0u8..8), 1..200)
        ) {
            let mut s = Scheduler::new();
            let mut last: [Option<u64>; Topic::COUNT] = [None; Topic::COUNT];
            let mut now = 0u64;
            for (advance, value, stale, null, reset) in steps {
                now += advance;
                if reset == 0 {
                    s.reset();
                }
                let o = Observation { stale, ..obs((!null).then_some(value)) };
                for p in drain(&mut s, now, &o) {
                    let slot = &mut last[p.topic.index()];
                    if let Some(prev) = *slot {
                        prop_assert!(now - prev >= MIN_INTERVAL_MS, "{:?} at {prev} and {now}", p.topic);
                    }
                    *slot = Some(now);
                }
            }
        }
    }
}
