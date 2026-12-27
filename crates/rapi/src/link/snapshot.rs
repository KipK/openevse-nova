use super::types::RunCommand;
use super::variant::{self, CheckState, Family, SafetyCheck};
use crate::typed::{CurrentRange, FaultCounters, Meter, Settings, Temperatures, Variant, Version};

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
    /// When the `$GS` (polled or resync) whose reply was observed last was sent: that reply set
    /// `state` and `vflags`, at or after this time. An `$AT` updates them without changing this.
    /// The final check of a foreign switch (`m1-ota` D5) needs a reply to a `$GS` sent at or
    /// after its request: one received after the request may have been sent before it.
    pub status_sent_at_ms: Option<u64>,
    /// The number ([`super::Link::status_sends`]) of the `$GS` whose reply was observed last:
    /// the final check counts a reply only when this is above the count read at its request, so
    /// a `$GS` sent in the same millisecond before the request never counts (safety review of
    /// the `m1-ota` glue, item 3).
    pub status_reply_to: Option<u64>,
    pub elapsed_s: Option<Observed<u32>>,
    /// Current capacity in force, from `$AT`, `$GC`, `$GE` or the `$SC` reply.
    pub capacity_a: Option<Observed<u8>>,
    pub current_range: Option<Observed<CurrentRange>>,
    /// Controller maximum (`$GC` field 4 without the PP cable clamp, design D11).
    pub controller_max_a: Option<Observed<u8>>,
    /// PP cable rating when the controller clamps to it (design D11). The inner `None`
    /// means "no cable limit reported" at that observation; the outer `None` means never
    /// observed.
    pub cable_cap_a: Option<Observed<Option<u8>>>,
    pub settings: Option<Observed<Settings>>,
    /// The build that `settings` was read from. Not always the one of `version`: a resync reads
    /// `$GV` first, and the controller may have been updated.
    pub settings_variant: Option<Variant>,
    pub meter: Option<Observed<Meter>>,
    pub temperatures: Option<Observed<Temperatures>>,
    /// The last `$GF` answered; a refused or failed one leaves it.
    pub fault_counters: Option<Observed<FaultCounters>>,
    /// Latest `$FS`/`$FE` of the current controller boot, including the re-send after
    /// `$AB`. Cleared by an `$AT` reporting state 0x00 (sent at every controller boot,
    /// before `$AB`), by `$AB` and by a detected lost reboot; kept while the link is down.
    pub run_command: Option<RunCommand>,
    /// The voltage check loop breaker tripped (change `m2-grid-voltage`, design D3): two lost
    /// reboots reported by the `$GG` voltage alone within 60000 ms. The check stays off, and
    /// no `$SV` follows the resync one, until Nova restarts (warning `voltage_check_disabled`).
    pub voltage_check_disabled: bool,
}

impl Snapshot {
    /// Variant from the last `$GV`; `Unknown` before the first one.
    pub fn variant(&self) -> Variant {
        self.version
            .as_ref()
            .map_or(Variant::Unknown, |v| v.value.variant)
    }

    /// Nearest known D10 table for the last `$GV` (v9 before the first one).
    pub fn family(&self) -> Family {
        Family::of(&self.variant())
    }

    /// Safety checks the last `$GE` shows disabled, read with the nearest known table.
    pub fn disabled_safety_checks(&self) -> heapless::Vec<SafetyCheck, 8> {
        let mut out = heapless::Vec::new();
        if let Some(s) = &self.settings {
            for check in variant::disabled_safety_checks(self.family(), s.value.flags) {
                // Cannot fail: the table has exactly 8 safety rows.
                let _ = out.push(check);
            }
        }
        out
    }

    /// What the last `$GE` tells of `check`, on the build it was read from.
    pub fn check_state(&self, check: SafetyCheck) -> CheckState {
        match (&self.settings, &self.settings_variant) {
            (Some(s), Some(build)) => variant::check_state(build, s.value.flags, check),
            _ => CheckState::NotReported,
        }
    }

    /// Whether PP auto-ampacity clamps the controller maximum (D10 "PP active").
    pub fn pp_auto_ampacity_active(&self) -> bool {
        let flags = self.settings.as_ref().map_or(0, |s| s.value.flags);
        variant::pp_auto_ampacity_active(&self.variant(), flags)
    }
}

pub(crate) fn observed<T>(value: T, now_ms: u64) -> Option<Observed<T>> {
    Some(Observed {
        value,
        observed_at_ms: now_ms,
    })
}
