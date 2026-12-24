//! Energy counters and debounced vehicle presence (change `m2-phases-energy-meter`, design
//! D1–D3). They live on core 1, in RAM only, start at 0 at boot and are never reset: core 0's
//! `energy::Meter` takes deltas from them. Nothing here reads a clock or touches control:
//! the debounced presence feeds the meter only and replaces `vehicle_connected` nowhere.
use rapi::link::{Health, Observed, Snapshot, MAX_VOLTAGE_MV};

use super::{vehicle_presence, STATE_C, VFLAG_BOOT_LOCK};
use crate::energy::{Saved, NJ_PER_MWH, NJ_PER_WH};

/// Longest interval between two `$GG` readings that counts (D2): the rest of a gap is lost.
pub const MAX_STEP_MS: u64 = 3000;
/// Plausible `$GG` current range, in mA (D2).
pub const MAX_CURRENT_MA: i32 = 80_000;

/// What core 0 reads from core 1 (D1). Wrapping counters since boot, never reset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnergyCounters {
    /// Energy since boot in nJ (mV × mA × phases × ms), wrapping.
    pub energy_nj: u64,
    /// Charge time since boot in ms, wrapping.
    pub charge_ms: u64,
    /// Plug-ins seen since boot: `Some(false)` to `Some(true)` of `presence`. The first
    /// presence after boot (`None` to `Some(true)`) is not one.
    pub plug_ins: u32,
    /// `(energy_nj, charge_ms)` at the last plug-in.
    pub at_plug_in: Option<(u64, u64)>,
    /// Debounced vehicle presence: `None` only from boot until the first reading, kept across
    /// a link loss. One reading with a vehicle sets it; two consecutive ones without clear it.
    pub presence: Option<bool>,
    /// `presence` is known, no unplug is pending and the latest post-resync reading agrees
    /// with it. A reading with state 0x00 or the boot-lock flag makes it false.
    pub settled: bool,
    /// Observation time of the last post-resync status reading taken (the older of its state
    /// and vflags), the one behind `presence` and `settled`; `None` before the first. Core 0
    /// refuses an import unless it is later than the `$GU` answer (D7).
    pub reading_at_ms: Option<u64>,
}

/// The open session so far, rounded down (change `m2-session-limits`, design D2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Session {
    pub energy_wh: u32,
    pub charge_s: u32,
}

/// The readings of a turn say that the vehicle is gone (change `m2-session-limits`, design D4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Departure {
    /// The open session ended, one that the previous run began included.
    SessionEnded,
    /// The first presence known since boot is an absence, and the saved session was closed.
    AbsentAtBoot,
}

/// The two status observations a reading is made of, to tell a new reading from the last.
type StatusKey = (Option<Observed<u8>>, Option<Observed<u16>>);

/// Core 1's integrator and presence debouncer, fed after every link line.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct EnergyTracker {
    counters: EnergyCounters,
    /// `(energy_nj, charge_ms)` at the start of the open session, by the rules of core 0's
    /// `Meter`: before 0, wrapping, for one that the previous run began. `None`: no session.
    session_from: Option<(u64, u64)>,
    /// A resync of the current generation was seen done: readings before it never count.
    baselined: bool,
    generation: u32,
    /// `observed_at_ms` of the `$GG` reading last taken, whatever the link state.
    seen_meter_ms: Option<u64>,
    /// Previous `$GG` of this synced run; `None` after a link loss (no gap is bridged).
    prev_obs_ms: Option<u64>,
    seen_status: StatusKey,
    /// One reading without a vehicle was seen since the last one with a vehicle.
    pending_unplug: bool,
}

/// Inputs of one turn that the tracker does not own.
pub(super) struct Turn<'a> {
    pub snapshot: &'a Snapshot,
    pub health: Health,
    pub now_ms: u64,
    /// Maximum age of a status reading (the charger's state age).
    pub state_max_age_ms: u32,
    pub voltage_mv: u32,
    pub phases: u8,
}

impl EnergyTracker {
    /// The tracker at boot, with the session that core 0's meter saved: an open one goes on until
    /// a reading shows no vehicle.
    pub(super) fn restored(saved: &Saved) -> EnergyTracker {
        // 2.5 GWh at most: a damaged record cannot wrap.
        let energy_nj =
            (u128::from(saved.session_mwh) * NJ_PER_MWH).min(u128::from(u64::MAX / 2)) as u64;
        let charge_ms = u64::from(saved.session_time_s) * 1000;
        EnergyTracker {
            session_from: saved
                .session_open
                .then(|| (energy_nj.wrapping_neg(), charge_ms.wrapping_neg())),
            ..EnergyTracker::default()
        }
    }

    /// The session so far; `None` without a vehicle, and before the first reading when the saved
    /// session was closed.
    pub(super) fn session(&self) -> Option<Session> {
        let (from_nj, from_ms) = self.session_from?;
        let energy_nj = self.counters.energy_nj.wrapping_sub(from_nj);
        let charge_ms = self.counters.charge_ms.wrapping_sub(from_ms);
        Some(Session {
            energy_wh: u32::try_from(energy_nj / NJ_PER_WH as u64).unwrap_or(u32::MAX),
            charge_s: u32::try_from(charge_ms / 1000).unwrap_or(u32::MAX),
        })
    }

    pub(super) fn counters(&self) -> EnergyCounters {
        self.counters
    }

    /// Takes the readings of this turn; whether they show that the vehicle is gone.
    #[must_use]
    pub(super) fn observe(&mut self, t: &Turn<'_>) -> Option<Departure> {
        let open = self.session_from.is_some();
        let presence = self.counters.presence;
        self.take(t);
        // One reading at most is taken: no other session began in the same turn.
        if self.counters.presence != Some(false) || presence == Some(false) {
            return None;
        }
        Some(if open {
            Departure::SessionEnded
        } else {
            Departure::AbsentAtBoot
        })
    }

    fn take(&mut self, t: &Turn<'_>) {
        let snap = t.snapshot;
        let status = (snap.state, snap.vflags);
        if t.health != Health::Up {
            // Presence is kept; what is not: the gap, and the claim that it was just read.
            self.baselined = false;
            self.prev_obs_ms = None;
            self.counters.settled = false;
            self.seen_meter_ms = snap.meter.map(|o| o.observed_at_ms);
            self.seen_status = status;
            return;
        }
        if !self.baselined || self.generation != snap.sync_generation {
            // The resync's own readings are before it: they open and close nothing (A12).
            self.baselined = true;
            self.generation = snap.sync_generation;
            self.pending_unplug = false;
            self.counters.settled = false;
            self.prev_obs_ms = None;
            self.seen_meter_ms = snap.meter.map(|o| o.observed_at_ms);
            self.seen_status = status;
            return;
        }
        self.integrate(t);
        if status != self.seen_status {
            self.seen_status = status;
            self.take_reading(t);
        }
    }

    fn charging_now(t: &Turn<'_>) -> bool {
        t.snapshot.state.is_some_and(|s| {
            s.value == STATE_C
                && t.now_ms
                    .checked_sub(s.observed_at_ms)
                    .is_some_and(|age| age <= u64::from(t.state_max_age_ms))
        })
    }

    /// One step per new `$GG` reading (D2).
    fn integrate(&mut self, t: &Turn<'_>) {
        let Some(meter) = t.snapshot.meter else {
            return;
        };
        let at = meter.observed_at_ms;
        if self.seen_meter_ms == Some(at) {
            return;
        }
        self.seen_meter_ms = Some(at);
        let prev = self.prev_obs_ms;
        self.prev_obs_ms = Some(prev.map_or(at, |p| p.max(at)));
        let Some(prev) = prev else {
            return;
        };
        if !Self::charging_now(t) {
            return;
        }
        let dt_ms = at.saturating_sub(prev).min(MAX_STEP_MS);
        self.counters.charge_ms = self.counters.charge_ms.wrapping_add(dt_ms);
        if let Some(power_uw) = power_uw(meter.value.current_ma, t.voltage_mv, t.phases) {
            self.counters.energy_nj = self.counters.energy_nj.wrapping_add(power_uw * dt_ms);
        }
    }

    /// Presence from a new, synced, post-resync status reading (D3).
    fn take_reading(&mut self, t: &Turn<'_>) {
        let c = &mut self.counters;
        let (state, vflags) = (t.snapshot.state, t.snapshot.vflags);
        if let Some(at) = match (state, vflags) {
            (Some(s), Some(v)) => Some(s.observed_at_ms.min(v.observed_at_ms)),
            (s, v) => s.map(|s| s.observed_at_ms).or(v.map(|v| v.observed_at_ms)),
        } {
            c.reading_at_ms = Some(at);
        }
        // The one presence rule (F14), minus the boot-locked controller (A12): its readings
        // carry no presence.
        let boot_locked = t
            .snapshot
            .vflags
            .is_some_and(|v| v.value & VFLAG_BOOT_LOCK != 0);
        let raw = if boot_locked {
            None
        } else {
            vehicle_presence(
                t.snapshot,
                t.health,
                t.now_ms,
                u64::from(t.state_max_age_ms),
            )
        };
        let Some(raw) = raw else {
            c.settled = false;
            return;
        };
        if raw {
            if c.presence == Some(false) {
                c.plug_ins = c.plug_ins.wrapping_add(1);
                c.at_plug_in = Some((c.energy_nj, c.charge_ms));
            }
            c.presence = Some(true);
            self.session_from.get_or_insert((c.energy_nj, c.charge_ms));
            self.pending_unplug = false;
        } else if c.presence == Some(false) {
            self.pending_unplug = false;
        } else if !self.pending_unplug {
            self.pending_unplug = true;
        } else {
            c.presence = Some(false);
            self.session_from = None;
            self.pending_unplug = false;
        }
        c.settled = c.presence == Some(raw) && !self.pending_unplug;
    }
}

/// `V_mV × I_mA × phases` in µW; `None` for a current outside 0..=80000 mA (D2). `phases` is
/// clamped to 1..=3.
fn power_uw(current_ma: i32, voltage_mv: u32, phases: u8) -> Option<u64> {
    if !(0..=MAX_CURRENT_MA).contains(&current_ma) {
        return None;
    }
    let v = u64::from(voltage_mv.min(MAX_VOLTAGE_MV));
    Some(v * u64::from(current_ma.unsigned_abs()) * u64::from(phases.clamp(1, 3)))
}

/// Charging power in W, `V × I × phases / 1e6`; `None` for an implausible current.
pub(super) fn power_w(current_ma: i32, voltage_mv: u32, phases: u8) -> Option<i32> {
    // At most 480000 × 80000 × 3 / 1e6 = 115200, inside `i32`.
    power_uw(current_ma, voltage_mv, phases).and_then(|uw| i32::try_from(uw / 1_000_000).ok())
}

#[cfg(test)]
mod session_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_follows_the_phase_count() {
        assert_eq!(power_w(16_000, 230_000, 3), Some(11_040));
        assert_eq!(power_w(16_000, 230_000, 1), Some(3_680));
        assert_eq!(power_w(-1, 230_000, 1), None);
        assert_eq!(power_w(80_001, 230_000, 1), None);
        assert_eq!(power_w(i32::MAX, 230_000, 3), None);
        assert_eq!(power_w(80_000, 260_000, 3), Some(62_400));
    }
}
