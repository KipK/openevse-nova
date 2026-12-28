//! Nova's energy meter on core 0 (change `m2-phases-energy-meter`, design D1, D3, D7).
//!
//! Core 1's `Charger` integrates and publishes [`EnergyCounters`]: wrapping, RAM only, zero at
//! boot. The [`Meter`] takes deltas from the snapshots it is given and turns them into the
//! total and the session, which outlive a restart through [`Saved`]. It reads no clock: each
//! snapshot comes with `read_at_ms`, the charger clock at which it was read, and with the wall
//! clock once it is set, which dates the session (`m4-session-history` D2).
//!
//! Ownership: one owner (the `ConfigManager`, under its lock) feeds it snapshots, stores its
//! [`Meter::save_record`] and stages reset and import. Every call completes synchronously, so
//! nothing is half-applied when a caller goes away: a staged job stays until the owner applies
//! or abandons it.
//!
//! Units: energy is held in nJ and time in ms, so rounding never builds up; only [`Saved`]
//! (mWh, s) and the getters (Wh, s) are rounded down.
use crate::charger::{EnergyCounters, MAX_CURRENT_MA, MAX_STEP_MS};
use rapi::link::MAX_VOLTAGE_MV;

/// 1 mWh = 3.6 J.
pub const NJ_PER_MWH: u128 = 3_600_000_000;
/// 1 Wh = 3600 J.
pub const NJ_PER_WH: u128 = 1000 * NJ_PER_MWH;
/// Highest power the counters can carry, µW (D1 step 2): 480000 mV × 80000 mA × 3 phases
/// (the link's `$SV` ceiling, `m2-grid-voltage` D1).
const MAX_POWER_UW: u128 = MAX_VOLTAGE_MV as u128 * MAX_CURRENT_MA as u128 * 3;

/// The meter as it is saved and restored (the config crate's `EnergyV1` carries the same
/// fields, D4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saved {
    pub total_mwh: u64,
    pub session_mwh: u64,
    pub session_time_s: u32,
    pub session_open: bool,
    /// An import is allowed: never saved, or reset since the last import (D4).
    pub importable: bool,
    /// When the session opened, UTC; 0 when unknown.
    pub session_started_at_s: u32,
}

impl Saved {
    /// No meter saved, or an unreadable one: zero, closed, importable (D4).
    pub const FRESH: Saved = Saved {
        total_mwh: 0,
        session_mwh: 0,
        session_time_s: 0,
        session_open: false,
        importable: true,
        session_started_at_s: 0,
    };
}

impl Default for Saved {
    fn default() -> Self {
        Self::FRESH
    }
}

/// A session that ended, as the history lists it (`m4-session-history` D1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClosedSession {
    /// When it opened, UTC; 0 when unknown.
    pub started_at_s: u32,
    /// Without the pauses.
    pub charge_time_s: u32,
    pub energy_wh: u32,
}

/// What one [`Meter::observe`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use]
pub struct Observation {
    /// The snapshot was not later than the previous one and changed nothing (D1 step 1).
    pub stale: bool,
    /// The deltas were implausible: discarded, and the snapshot is the new baseline. The
    /// owner logs it (D1 step 2).
    pub rebaselined: bool,
    /// The session that closed (an unplug, or a plug-in while one was open): save at once (D5).
    /// The older one when the snapshot closed two.
    pub closed: Option<ClosedSession>,
}

/// Why a reset or an import was not staged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageError {
    /// A reset or an import is already staged.
    Busy,
    /// An import was already done since the last reset.
    NotImportable,
    /// The last snapshot is not settled, its presence disagrees with the session, or its
    /// status reading is not later than the `$GU` answer (D7).
    SessionChanging,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Reset,
    Import,
}

/// A reset or import waiting for its store (D7).
#[derive(Clone, Copy, Debug)]
struct Staged {
    job: Job,
    record: Saved,
    total_nj: u128,
    session_nj: u128,
    session_ms: u64,
    session_starts: u32,
}

/// Total and session energy, restored at boot and fed with core 1's snapshots (D1).
#[derive(Clone, Debug)]
pub struct Meter {
    total_nj: u128,
    session_nj: u128,
    session_ms: u64,
    session_open: bool,
    /// When the session opened, UTC; 0 when unknown.
    started_at_s: u32,
    /// When it opened on the clock of `read_at_ms`, while it is open and waits for its date. `None`
    /// for a restored session: it opened in an earlier boot.
    undated_since_ms: Option<u64>,
    importable: bool,
    /// The baseline: the counters of the last snapshot taken. Zero at boot, as on core 1.
    last: EnergyCounters,
    last_read_at_ms: Option<u64>,
    /// Bumped whenever a new session starts, so a reset knows whether the session it zeroes
    /// is still the one it staged against.
    session_starts: u32,
    /// The record last known to be in storage.
    stored: Saved,
    staged: Option<Staged>,
}

impl Default for Meter {
    fn default() -> Self {
        Self::restore(Saved::FRESH)
    }
}

impl Meter {
    /// The meter at boot, from the saved record (or [`Saved::FRESH`]). Its baseline is zero:
    /// the counters of this boot start there.
    pub fn restore(saved: Saved) -> Self {
        Self {
            total_nj: u128::from(saved.total_mwh) * NJ_PER_MWH,
            session_nj: u128::from(saved.session_mwh) * NJ_PER_MWH,
            session_ms: u64::from(saved.session_time_s) * 1000,
            session_open: saved.session_open,
            started_at_s: saved.session_started_at_s,
            undated_since_ms: None,
            importable: saved.importable,
            last: EnergyCounters::default(),
            last_read_at_ms: None,
            session_starts: 0,
            stored: saved,
            staged: None,
        }
    }

    /// Take one snapshot of core 1's counters, read at `read_at_ms` on the charger clock
    /// (D1 steps 1–5). `utc_s` is the wall clock at that moment, `None` until it is set.
    pub fn observe(
        &mut self,
        read_at_ms: u64,
        counters: &EnergyCounters,
        utc_s: Option<u32>,
    ) -> Observation {
        let mut out = Observation::default();
        if self.last_read_at_ms.is_some_and(|last| read_at_ms <= last) {
            out.stale = true;
            return out;
        }
        // The boot baseline was taken at time 0 of the same clock.
        let span_ms = read_at_ms - self.last_read_at_ms.unwrap_or(0);
        let mut d_nj = counters.energy_nj.wrapping_sub(self.last.energy_nj);
        let mut d_ms = counters.charge_ms.wrapping_sub(self.last.charge_ms);
        if !plausible(d_nj, d_ms, span_ms) {
            out.rebaselined = true;
            d_nj = 0;
            d_ms = 0;
        }
        let plugged_in = counters.plug_ins != self.last.plug_ins;
        self.last = *counters;
        self.last_read_at_ms = Some(read_at_ms);
        if let (Some(opened_ms), Some(utc_s)) = (self.undated_since_ms, utc_s) {
            let age_s = u32::try_from((read_at_ms - opened_ms) / 1000).unwrap_or(u32::MAX);
            self.started_at_s = utc_s.saturating_sub(age_s);
            self.undated_since_ms = None;
        }

        self.total_nj = self.total_nj.saturating_add(u128::from(d_nj));
        if plugged_in {
            // A plug-in implies the close of an open session.
            out.closed = self.session_open.then(|| self.close_session());
            self.start_session(read_at_ms, utc_s);
            // Exactly the energy since the plug-in, whatever else the window held; a missing
            // or implausible plug-in point opens the session at 0 instead.
            let since = counters.at_plug_in.and_then(|(at_nj, at_ms)| {
                let since_nj = counters.energy_nj.wrapping_sub(at_nj);
                let since_ms = counters.charge_ms.wrapping_sub(at_ms);
                plausible(since_nj, since_ms, read_at_ms).then_some((since_nj, since_ms))
            });
            match since {
                Some((since_nj, since_ms)) => {
                    self.session_nj = u128::from(since_nj);
                    self.session_ms = since_ms;
                }
                None => out.rebaselined = true,
            }
        } else if self.session_open {
            self.session_nj = self.session_nj.saturating_add(u128::from(d_nj));
            self.session_ms = self.session_ms.saturating_add(d_ms);
        }

        match counters.presence {
            Some(false) if self.session_open => {
                let closed = self.close_session();
                out.closed.get_or_insert(closed);
            }
            // Only after a Nova boot with a closed saved session: a vehicle seen before any
            // plug-in of this boot. The session starts at this snapshot, so the energy between
            // core 1's first reading and it goes to the total only (accepted, D3 scoping).
            Some(true) if !self.session_open && !plugged_in => {
                self.start_session(read_at_ms, utc_s)
            }
            _ => {}
        }
        out
    }

    fn close_session(&mut self) -> ClosedSession {
        self.session_open = false;
        self.undated_since_ms = None;
        ClosedSession {
            started_at_s: self.started_at_s,
            charge_time_s: self.session_charge_time_s(),
            energy_wh: u32::try_from(self.session_wh()).unwrap_or(u32::MAX),
        }
    }

    fn start_session(&mut self, read_at_ms: u64, utc_s: Option<u32>) {
        self.session_nj = 0;
        self.session_ms = 0;
        self.session_open = true;
        self.started_at_s = utc_s.unwrap_or(0);
        self.undated_since_ms = utc_s.is_none().then_some(read_at_ms);
        self.session_starts = self.session_starts.wrapping_add(1);
    }

    pub fn total_wh(&self) -> u64 {
        to_u64(self.total_nj / NJ_PER_WH)
    }

    pub fn session_wh(&self) -> u64 {
        to_u64(self.session_nj / NJ_PER_WH)
    }

    pub fn session_charge_time_s(&self) -> u32 {
        u32::try_from(self.session_ms / 1000).unwrap_or(u32::MAX)
    }

    pub fn session_open(&self) -> bool {
        self.session_open
    }

    pub fn importable(&self) -> bool {
        self.importable
    }

    /// The last snapshot is settled and agrees with the session (D7).
    pub fn session_settled(&self) -> bool {
        self.last.settled && self.last.presence == Some(self.session_open)
    }

    /// Observation time of the status reading behind the last snapshot's presence, on the
    /// charger clock; `None` before any reading of this boot. An import waits until it is
    /// later than the `$GU` answer (D7).
    pub fn last_reading_at_ms(&self) -> Option<u64> {
        self.last.reading_at_ms
    }

    fn values(&self) -> Saved {
        Saved {
            total_mwh: to_u64(self.total_nj / NJ_PER_MWH),
            session_mwh: to_u64(self.session_nj / NJ_PER_MWH),
            session_time_s: self.session_charge_time_s(),
            session_open: self.session_open,
            importable: self.importable,
            session_started_at_s: self.started_at_s,
        }
    }

    /// What a periodic or close save stores now; `None` while a reset or import is staged, so
    /// that no value read before it can be stored after it (D7). Saves wait for the staged
    /// job and are built from the applied meter.
    pub fn save_record(&self) -> Option<Saved> {
        self.staged.is_none().then(|| self.values())
    }

    /// A save is due: nothing staged, and the record differs from the one last stored in more than
    /// the date of the session, which goes with the next save (`m4-session-history` D2).
    pub fn dirty(&self) -> bool {
        let stored = Saved {
            session_started_at_s: self.started_at_s,
            ..self.stored
        };
        self.save_record().is_some_and(|r| r != stored)
    }

    /// The store of `record` (from [`Meter::save_record`]) succeeded.
    pub fn mark_saved(&mut self, record: Saved) {
        self.stored = record;
    }

    /// The staged reset or import record, to store; `None` when nothing is staged.
    pub fn staged(&self) -> Option<Saved> {
        self.staged.map(|s| s.record)
    }

    /// Stage a reset: zeros, importable, the session kept open or closed (D7).
    pub fn stage_reset(&mut self) -> Result<Saved, StageError> {
        if self.staged.is_some() {
            return Err(StageError::Busy);
        }
        let record = Saved {
            total_mwh: 0,
            session_mwh: 0,
            session_time_s: 0,
            session_open: self.session_open,
            importable: true,
            session_started_at_s: self.started_at_s,
        };
        Ok(self.stage(Job::Reset, record))
    }

    /// Stage an import of the controller's lifetime total `controller_total_wh` (`$GU`): the
    /// total becomes that times `phases` plus the open session, which the controller has not
    /// added yet (D7, A10). `phases` is clamped to 1..=3.
    ///
    /// `gu_answered_at_ms` is when the `$GU` answer was observed, on the charger clock. The
    /// session check holds only on a status reading observed after it: the controller adds
    /// its session to `$GU` at unplug, before Nova has a reading of it (D7).
    pub fn stage_import(
        &mut self,
        controller_total_wh: u64,
        phases: u8,
        gu_answered_at_ms: u64,
    ) -> Result<Saved, StageError> {
        if self.staged.is_some() {
            return Err(StageError::Busy);
        }
        if !self.importable {
            return Err(StageError::NotImportable);
        }
        let read_after_gu = self
            .last
            .reading_at_ms
            .is_some_and(|at| at > gu_answered_at_ms);
        if !read_after_gu || !self.session_settled() {
            return Err(StageError::SessionChanging);
        }
        let mut record = self.values();
        let session_mwh = if self.session_open {
            record.session_mwh
        } else {
            0
        };
        record.total_mwh = controller_total_wh
            .saturating_mul(u64::from(phases.clamp(1, 3)))
            .saturating_mul(1000)
            .saturating_add(session_mwh);
        record.importable = false;
        Ok(self.stage(Job::Import, record))
    }

    fn stage(&mut self, job: Job, record: Saved) -> Saved {
        self.staged = Some(Staged {
            job,
            record,
            total_nj: self.total_nj,
            session_nj: self.session_nj,
            session_ms: self.session_ms,
            session_starts: self.session_starts,
        });
        record
    }

    /// The staged record was stored: apply it plus the energy counted since staging (D7).
    /// Returns false when nothing was staged.
    pub fn apply_staged(&mut self) -> bool {
        let Some(s) = self.staged.take() else {
            return false;
        };
        let counted_nj = self.total_nj.saturating_sub(s.total_nj);
        self.total_nj = (u128::from(s.record.total_mwh) * NJ_PER_MWH).saturating_add(counted_nj);
        match s.job {
            Job::Reset => {
                self.importable = true;
                // A session started since staging holds only energy after it: kept whole.
                if self.session_starts == s.session_starts {
                    self.session_nj = self.session_nj.saturating_sub(s.session_nj);
                    self.session_ms = self.session_ms.saturating_sub(s.session_ms);
                }
            }
            Job::Import => self.importable = false,
        }
        self.stored = s.record;
        true
    }

    /// The staged store failed or was dropped: the meter keeps its values.
    pub fn abandon_staged(&mut self) {
        self.staged = None;
    }
}

/// Deltas of `d_nj` and `d_ms` over `span_ms` of the charger clock are within what core 1
/// can count: at most `MAX_POWER_UW` and one step of 3000 ms more than the span (D1 step 2).
fn plausible(d_nj: u64, d_ms: u64, span_ms: u64) -> bool {
    let limit_ms = u128::from(span_ms) + u128::from(MAX_STEP_MS);
    u128::from(d_nj) <= MAX_POWER_UW * limit_ms && u128::from(d_ms) <= limit_ms
}

fn to_u64(v: u128) -> u64 {
    u64::try_from(v).unwrap_or(u64::MAX)
}
