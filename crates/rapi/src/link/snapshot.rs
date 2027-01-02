use super::types::{Health, RunCommand};
use super::variant::{self, CheckState, Family, SafetyCheck};
use super::{STATE_SLEEPING, VFLAG_BOOT_LOCK, VFLAG_HARD_FAULT, VFLAG_RELAY_CLOSED};
use crate::typed::{
    Calibration, CurrentRange, FaultCounters, Meter, Settings, Temperatures, Variant, Version,
};

/// `ECVF_EV_CONNECTED`, vflags bit 0x0100: valid with the pilot not at N12, which state A and
/// the sleeping state keep.
pub(super) const VFLAG_EV_CONNECTED: u16 = 0x0100;
const STATE_A: u8 = 0x01;
const STATE_B: u8 = 0x02;
const STATE_C: u8 = 0x03;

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
    /// A whole line came from a controller since Nova started, whatever it said: one that only answers
    /// `$NK` is there too (change `m6-reset-without-controller`, D1). Never false again.
    pub heard: bool,
    /// Incremented by every completed resync. Targets must carry it.
    pub sync_generation: u32,
    /// Heartbeat verified (`<interval> 6` echoed) in the current controller boot.
    pub heartbeat_available: bool,
    pub version: Option<Observed<Version>>,
    /// J1772 state (`$GS`/`$AT` field 1).
    pub state: Option<Observed<u8>>,
    /// `state` is a 0xFF that counts as Nova's (change `m3-disable-while-paused`, D5, D6).
    pub own_disabled: bool,
    /// Nova sent `$FD`, and neither `$FS` nor `$FE` since; no reading showed that it failed or that
    /// the controller woke.
    pub switching_off: bool,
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
    /// What the cable plugged in carries at least: the maximum that the controller, which read the
    /// cable, did not lower. It never gives the rating itself. Not a cap; kept while the
    /// controller sleeps with the vehicle connected, forgotten when the link is lost.
    pub cable_at_least_a: Option<u8>,
    pub settings: Option<Observed<Settings>>,
    /// The build that `settings` was read from. Not always the one of `version`: a resync reads
    /// `$GV` first, and the controller may have been updated.
    pub settings_variant: Option<Variant>,
    pub meter: Option<Observed<Meter>>,
    pub temperatures: Option<Observed<Temperatures>>,
    /// The last `$GF` answered; a refused or failed one leaves it.
    pub fault_counters: Option<Observed<FaultCounters>>,
    /// The last `$GA` answered; a refused or failed one leaves it.
    pub calibration: Option<Observed<Calibration>>,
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

    /// What the last `$GE` tells of `check`, on the build it was read from.
    pub fn check_state(&self, check: SafetyCheck) -> CheckState {
        match (&self.settings, &self.settings_variant) {
            (Some(s), Some(build)) => variant::check_state(build, s.value.flags, check),
            _ => CheckState::NotReported,
        }
    }

    /// Whether the controller reads the rating of the cable, by the last `$GE` and the build it was
    /// read from; `None` until read, or on a version that does not parse. A build of generation 8
    /// always reads it or never does (change `m3-cable-current-detection`, F5).
    pub fn cable_detection(&self) -> Option<bool> {
        let (settings, build) = (self.settings.as_ref()?, self.settings_variant.as_ref()?);
        (*build != Variant::Unknown)
            .then(|| variant::pp_auto_ampacity_active(build, settings.value.flags))
    }

    /// The hardware maximum of the controller; `None` until read, and at service level 1, where `$GC`
    /// gives a fixed 24 A in its place (change `m3-controller-installer-tools`, F5).
    pub fn hardware_max_a(&self) -> Option<u8> {
        let (settings, range) = (self.settings?, self.current_range?);
        (variant::service_level(settings.value.flags) == 2).then_some(range.value.hw_max_a)
    }

    /// Whether PP auto-ampacity clamps the controller maximum (D10 "PP active").
    pub fn pp_auto_ampacity_active(&self) -> bool {
        let flags = self.settings.as_ref().map_or(0, |s| s.value.flags);
        variant::pp_auto_ampacity_active(&self.variant(), flags)
    }
}

/// F14, the one vehicle-presence rule (state API `vehicle_connected`, the foreign-image check
/// of `m1-ota` D5, and the installer commands, which add the boot lock to it): `Some(true)` for
/// state B or C, or the EV-connected flag in state A or sleeping; `Some(false)` for state A or
/// sleeping without it; `None` (unknown) when the link is not up, either reading is missing or
/// older than `max_age_ms`, or the state is anything else (0x00, 0xFF, a fault). Both the state and
/// the vflags must be fresh.
pub fn vehicle_presence(
    snapshot: &Snapshot,
    health: Health,
    now_ms: u64,
    max_age_ms: u64,
) -> Option<bool> {
    if health != Health::Up || snapshot.switching_off {
        return None;
    }
    let (state, vflags) = (snapshot.state?, snapshot.vflags?);
    let fresh = |at_ms: u64| {
        now_ms
            .checked_sub(at_ms)
            .is_some_and(|age| age <= max_age_ms)
    };
    if !fresh(state.observed_at_ms) || !fresh(vflags.observed_at_ms) {
        return None;
    }
    let flag = vflags.value & VFLAG_EV_CONNECTED != 0;
    match state.value {
        STATE_B | STATE_C => Some(true),
        STATE_A | STATE_SLEEPING => Some(flag),
        _ => None,
    }
}

/// Nothing is plugged in and the controller rests without a fault (change `m4-physical-recovery`, D3):
/// [`vehicle_presence`] says no vehicle, so state A or asleep on fresh readings, and the flags confirm
/// it. None of them shows in the state of a sleeping controller: a hard fault (a welded relay, say),
/// its command to close the relay, or the boot lock, under which it does not read the pilot.
pub fn unplugged_at_rest(
    snapshot: &Snapshot,
    health: Health,
    now_ms: u64,
    max_age_ms: u64,
) -> bool {
    const DISPROOF: u16 = VFLAG_HARD_FAULT | VFLAG_RELAY_CLOSED | VFLAG_BOOT_LOCK;
    vehicle_presence(snapshot, health, now_ms, max_age_ms) == Some(false)
        && snapshot
            .vflags
            .is_some_and(|flags| flags.value & DISPROOF == 0)
}

pub(crate) fn observed<T>(value: T, now_ms: u64) -> Option<Observed<T>> {
    Some(Observed {
        value,
        observed_at_ms: now_ms,
    })
}
