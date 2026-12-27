/// Range of the `$SV` voltage: 100 V to 415 V nominal with about 15 % margin. Outside it
/// the value is a configuration error; it is clamped rather than sent as is.
pub const MIN_VOLTAGE_MV: u32 = 80_000;
pub const MAX_VOLTAGE_MV: u32 = 480_000;

/// Poll periods while synced (spec `rapi-link`, "Polling schedule").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PollPeriods {
    /// `$GG` (current and voltage).
    pub meter_ms: u32,
    /// `$GS` (state, elapsed time, vflags).
    pub status_ms: u32,
    /// `$GP` (temperatures).
    pub temperatures_ms: u32,
    /// `$GC` while a vehicle is connected (states 0x02 and 0x03).
    pub current_range_active_ms: u32,
    /// `$GC` otherwise.
    pub current_range_idle_ms: u32,
    /// `$GF` (fault counters), also read soon after a fault, whatever this period, and `$GA`
    /// (current sensor calibration).
    pub fault_counters_ms: u32,
}

impl Default for PollPeriods {
    fn default() -> Self {
        PollPeriods {
            meter_ms: 1000,
            status_ms: 5000,
            temperatures_ms: 30_000,
            current_range_active_ms: 5000,
            current_range_idle_ms: 30_000,
            fault_counters_ms: 300_000,
        }
    }
}

/// Link tuning (design D2). [`Link::new`](super::Link::new) sanitises out-of-range values
/// towards the safe side instead of failing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkConfig {
    /// Controller heartbeat interval, 1..=60 s (AVR overflow above 60, 0 disables
    /// supervision). The fallback current is always 6 A and is not configurable.
    pub heartbeat_interval_s: u8,
    /// Effective grid voltage until the first [`Link::set_voltage`](super::Link::set_voltage):
    /// the value of the first resync `$SV` (design D8 b; change `m2-grid-voltage`, D3). A
    /// controller default is sent minus 1 mV. `set_voltage` never changes this field.
    pub voltage_mv: u32,
    /// An attempt without a matching reply within this time has failed.
    pub reply_timeout_ms: u32,
    /// Consecutive failed attempts that make the link `Down`.
    pub failures_for_down: u8,
    /// Period of the `$GV` probe while down.
    pub probe_period_ms: u32,
    /// Pulses stop when the core has not refreshed a current-generation target for this
    /// long (design D7, owner decision Q3).
    pub target_ttl_ms: u32,
    /// Minimum spacing of corrective re-sends for an unchanged target (design D3).
    pub resend_min_interval_ms: u32,
    pub polls: PollPeriods,
}

/// The default [`LinkConfig::reply_timeout_ms`]. The firmware's console path waits this long
/// for a reply before its 504 (`m1-debug-console` D5), so the two cannot drift apart.
pub const DEFAULT_REPLY_TIMEOUT_MS: u32 = 2000;

impl Default for LinkConfig {
    fn default() -> Self {
        LinkConfig {
            heartbeat_interval_s: 30,
            voltage_mv: 230_000,
            reply_timeout_ms: DEFAULT_REPLY_TIMEOUT_MS,
            failures_for_down: 3,
            probe_period_ms: 5000,
            target_ttl_ms: 10_000,
            resend_min_interval_ms: 1000,
            polls: PollPeriods::default(),
        }
    }
}

impl LinkConfig {
    pub(crate) fn sanitized(mut self) -> LinkConfig {
        self.heartbeat_interval_s = self.heartbeat_interval_s.clamp(1, 60);
        self.reply_timeout_ms = self.reply_timeout_ms.max(1);
        self.failures_for_down = self.failures_for_down.max(1);
        self.probe_period_ms = self.probe_period_ms.max(1);
        self.target_ttl_ms = self.target_ttl_ms.max(1);
        self.voltage_mv = self.voltage_mv.clamp(MIN_VOLTAGE_MV, MAX_VOLTAGE_MV);
        let p = &mut self.polls;
        for period in [
            &mut p.meter_ms,
            &mut p.status_ms,
            &mut p.temperatures_ms,
            &mut p.current_range_active_ms,
            &mut p.current_range_idle_ms,
            &mut p.fault_counters_ms,
        ] {
            *period = (*period).max(1);
        }
        self
    }

    /// Pulse period: interval / 3, so two pulses may be lost before the controller trips.
    pub(crate) fn pulse_period_ms(&self) -> u64 {
        u64::from(self.heartbeat_interval_s) * 1000 / 3
    }
}
