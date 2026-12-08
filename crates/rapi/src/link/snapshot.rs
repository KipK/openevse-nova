use crate::typed::{CurrentRange, Energy, Meter, Settings, Temperatures, Version};

/// A value with the monotonic time of its last observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observed<T> {
    pub value: T,
    pub observed_at_ms: u64,
}

/// Latest controller values. Values keep their observation time when the link goes down
/// or the controller reboots: consumers judge freshness themselves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Incremented by every completed resync. Targets must carry it.
    pub sync_generation: u32,
    /// Heartbeat verified (`<interval> 6` echoed) in the current controller boot.
    pub heartbeat_available: bool,
    pub version: Option<Observed<Version>>,
    /// J1772 state (`$GS`/`$AT` field 1).
    pub state: Option<Observed<u8>>,
    pub vflags: Option<Observed<u16>>,
    pub elapsed_s: Option<Observed<u32>>,
    /// Current capacity in force, from `$AT`, `$GC`, `$GE` or the `$SC` reply.
    pub capacity_a: Option<Observed<u8>>,
    pub current_range: Option<Observed<CurrentRange>>,
    pub settings: Option<Observed<Settings>>,
    pub meter: Option<Observed<Meter>>,
    pub energy: Option<Observed<Energy>>,
    pub temperatures: Option<Observed<Temperatures>>,
}

pub(crate) fn observed<T>(value: T, now_ms: u64) -> Option<Observed<T>> {
    Some(Observed {
        value,
        observed_at_ms: now_ms,
    })
}
