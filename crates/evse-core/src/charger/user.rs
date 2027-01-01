//! User settings, wall clock and the temporary limit (design D7, D9, D12).
//!
//! Owner: the [`Charger`](super::Charger). A temporary limit is persisted with wall-clock
//! bounds; the resolver uses its monotonic image `until_ms`, fixed once from a plausible
//! clock and immune to later clock jumps. A restored limit whose image is not known yet
//! applies as the lower of the permanent and temporary limits: never extended, never
//! silently raised (architecture spec section 5.2).
use super::energy::Session;
use super::types::{
    LimitValue, Mode, Rejected, SessionLimit, TemporarySetting, UserSettings, MIN_LIMIT_MA,
    PLAUSIBLE_UNIX_S, TEMPORARY_MAX_S, TEMPORARY_MIN_S,
};
use super::vehicle::Vehicle;
use crate::constraints::{TemporaryLimit, UserLimit};

/// A start given without a car seen lasts for ages under this (`m5-manual-start` D2).
pub const START_UNSEEN_MS: u64 = 60_000;

/// A start given to the car that waits (`m5-manual-start` D2, D4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ManualStart {
    /// No car was seen yet. Not stored.
    Unseen { at_ms: u64 },
    /// It lasts until the car is known absent.
    Seen,
}

impl ManualStart {
    fn is_live(self, now_ms: u64) -> bool {
        match self {
            ManualStart::Unseen { at_ms } => now_ms.saturating_sub(at_ms) < START_UNSEEN_MS,
            ManualStart::Seen => true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct WallClock {
    at_ms: u64,
    unix_s: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct UserState {
    pub(crate) settings: UserSettings,
    pub(super) session_limit: Option<SessionLimit>,
    start: Option<ManualStart>,
    /// That start came from a Resume or a press whose wake Nova has not sent.
    start_unsent: bool,
    /// Bumped by every change of the settings, of the session limit and of
    /// [`UserState::start_given`].
    pub(crate) rev: u32,
    /// [`Charger::settings_asked`](super::Charger::settings_asked).
    pub(super) asked: bool,
    /// Monotonic end of `settings.temporary`; `None` while a restored one waits for a
    /// plausible clock.
    until_ms: Option<u64>,
    clock: Option<WallClock>,
}

/// Clamp a user limit into 6000 mA ..= installer maximum (6000 mA if the maximum is lower).
fn clamp_limit(limit_ma: u32, installer_max_ma: u32) -> u32 {
    limit_ma.clamp(MIN_LIMIT_MA, installer_max_ma.max(MIN_LIMIT_MA))
}

impl UserState {
    /// Restored settings, clamped into range. Returns whether a value was clamped. A
    /// restored temporary limit above the permanent one (a raising temporary limit) is
    /// dropped (`rev` + 1, not a clamp): its end would be fixed from the first plausible wall clock, and a
    /// plausible but wrong SNTP sample could extend it by up to 86400 s (config safety
    /// review). A lowering temporary limit is kept with its clock rule (design D7).
    pub(crate) fn restored(settings: UserSettings, installer_max_ma: u32) -> (UserState, bool) {
        let mut user = UserState {
            settings,
            session_limit: None,
            start: None,
            start_unsent: false,
            rev: 0,
            asked: false,
            until_ms: None,
            clock: None,
        };
        let clamped = user.clamp(installer_max_ma);
        if user
            .settings
            .temporary
            .is_some_and(|t| t.limit_ma > user.settings.permanent_ma)
        {
            user.drop_temporary();
        }
        (user, clamped)
    }

    /// Clamp the permanent and temporary limits; on a change, `rev` + 1 and `true`.
    pub(crate) fn clamp(&mut self, installer_max_ma: u32) -> bool {
        let before = self.settings;
        let s = &mut self.settings;
        s.permanent_ma = clamp_limit(s.permanent_ma, installer_max_ma);
        if let Some(t) = s.temporary.as_mut() {
            t.limit_ma = clamp_limit(t.limit_ma, installer_max_ma);
        }
        self.changed_from(before)
    }

    fn changed_from(&mut self, before: UserSettings) -> bool {
        let changed = self.settings != before;
        if changed {
            self.rev = self.rev.wrapping_add(1);
        }
        changed
    }

    /// The limit entering the resolver (design D7 "unknown expiry ⇒ lower").
    pub(crate) fn limit(&self) -> UserLimit {
        let permanent_ma = self.settings.permanent_ma;
        match (self.settings.temporary, self.until_ms) {
            (Some(t), Some(until_ms)) => UserLimit {
                permanent_ma,
                temporary: Some(TemporaryLimit {
                    limit_ma: t.limit_ma,
                    until_ms,
                }),
            },
            (Some(t), None) => UserLimit {
                permanent_ma: permanent_ma.min(t.limit_ma),
                temporary: None,
            },
            (None, _) => UserLimit {
                permanent_ma,
                temporary: None,
            },
        }
    }

    /// The temporary limit ends at `until_ms`; returns whether the settings changed.
    pub(crate) fn expire(&mut self, now_ms: u64) -> bool {
        match self.until_ms {
            Some(until_ms) if now_ms >= until_ms => self.drop_temporary(),
            _ => false,
        }
    }

    pub(crate) fn until_ms(&self) -> Option<u64> {
        self.until_ms.filter(|_| self.settings.temporary.is_some())
    }

    fn drop_temporary(&mut self) -> bool {
        let before = self.settings;
        self.settings.temporary = None;
        self.until_ms = None;
        self.changed_from(before)
    }

    /// The wall clock now, once a plausible one is set.
    pub(super) fn known_unix_s(&self, now_ms: u64) -> Option<u64> {
        let clock = self.clock?;
        let since_s = now_ms.saturating_sub(clock.at_ms) / 1000;
        Some(clock.unix_s.saturating_add(since_s)).filter(|s| *s >= PLAUSIBLE_UNIX_S)
    }

    /// Store the wall clock; fix the image of a restored temporary limit once a clock
    /// plausible for its record is known. Returns whether the settings changed.
    pub(crate) fn set_wall_clock(&mut self, now_ms: u64, unix_s: u64) -> bool {
        self.clock = Some(WallClock {
            at_ms: now_ms,
            unix_s,
        });
        let Some(t) = self.settings.temporary else {
            return false;
        };
        if self.until_ms.is_some() || unix_s < PLAUSIBLE_UNIX_S || unix_s < t.set_at_unix_s {
            return false;
        }
        if unix_s >= t.until_unix_s {
            return self.drop_temporary();
        }
        // A corrupt record cannot extend the limit beyond the longest allowed duration.
        let remaining_s = t
            .until_unix_s
            .saturating_sub(unix_s)
            .min(u64::from(TEMPORARY_MAX_S));
        self.until_ms = Some(now_ms.saturating_add(remaining_s.saturating_mul(1000)));
        false
    }

    pub(crate) fn check_limit(limit_ma: u32, installer_max_ma: u32) -> Result<(), Rejected> {
        if (MIN_LIMIT_MA..=installer_max_ma).contains(&limit_ma) {
            Ok(())
        } else {
            Err(Rejected::LimitOutOfRange {
                min_ma: MIN_LIMIT_MA,
                max_ma: installer_max_ma,
            })
        }
    }

    pub(crate) fn set_mode(&mut self, mode: Mode) -> bool {
        let before = self.settings;
        self.settings.mode = mode;
        self.changed_from(before)
    }

    pub(crate) fn set_permanent(
        &mut self,
        limit_ma: u32,
        installer_max_ma: u32,
    ) -> Result<bool, Rejected> {
        Self::check_limit(limit_ma, installer_max_ma)?;
        let before = self.settings;
        self.settings.permanent_ma = limit_ma;
        Ok(self.changed_from(before))
    }

    /// Validate a temporary limit at `now_ms`; returns the wall-clock time it is set at.
    pub(crate) fn check_temporary(
        &self,
        now_ms: u64,
        limit_ma: u32,
        duration_s: u32,
        installer_max_ma: u32,
    ) -> Result<u64, Rejected> {
        Self::check_limit(limit_ma, installer_max_ma)?;
        if !(TEMPORARY_MIN_S..=TEMPORARY_MAX_S).contains(&duration_s) {
            return Err(Rejected::DurationOutOfRange {
                min_s: TEMPORARY_MIN_S,
                max_s: TEMPORARY_MAX_S,
            });
        }
        self.known_unix_s(now_ms).ok_or(Rejected::ClockNotSet)
    }

    pub(crate) fn set_temporary(
        &mut self,
        now_ms: u64,
        limit_ma: u32,
        duration_s: u32,
        installer_max_ma: u32,
    ) -> Result<bool, Rejected> {
        let unix_s = self.check_temporary(now_ms, limit_ma, duration_s, installer_max_ma)?;
        let before = self.settings;
        self.settings.temporary = Some(TemporarySetting {
            limit_ma,
            set_at_unix_s: unix_s,
            until_unix_s: unix_s.saturating_add(u64::from(duration_s)),
        });
        self.until_ms = Some(now_ms.saturating_add(u64::from(duration_s).saturating_mul(1000)));
        Ok(self.changed_from(before))
    }

    pub(crate) fn clear_temporary(&mut self) -> bool {
        self.drop_temporary()
    }

    /// The start as it is stored: only once a car was seen.
    pub(super) fn start_given(&self) -> bool {
        self.start == Some(ManualStart::Seen)
    }

    /// As stored, so given to a car already seen.
    pub(super) fn restore_start(&mut self, given: bool) {
        self.start = given.then_some(ManualStart::Seen);
    }

    /// A start holds the gate open at `now_ms`.
    pub(super) fn is_started(&self, now_ms: u64) -> bool {
        self.start.is_some_and(|start| start.is_live(now_ms))
    }

    /// When the start ends if no car is seen.
    pub(super) fn start_ends_at_ms(&self) -> Option<u64> {
        match self.start? {
            ManualStart::Unseen { at_ms } => Some(at_ms.saturating_add(START_UNSEEN_MS)),
            ManualStart::Seen => None,
        }
    }

    /// Every change of the start goes through here; `rev` + 1 if what is stored changes.
    fn put_start(&mut self, start: Option<ManualStart>) -> bool {
        let before = self.start_given();
        self.start = start;
        self.start_unsent &= start.is_some();
        let changed = self.start_given() != before;
        if changed {
            self.rev = self.rev.wrapping_add(1);
        }
        changed
    }

    /// A start for the car seen now, or for the one to come. One that waits for its car is not
    /// extended.
    pub(super) fn give_start(&mut self, now_ms: u64, car_seen: bool) -> bool {
        let start = match self.start.filter(|start| start.is_live(now_ms)) {
            _ if car_seen => ManualStart::Seen,
            Some(start) => start,
            None => ManualStart::Unseen { at_ms: now_ms },
        };
        self.put_start(Some(start))
    }

    /// Ends the start with its time or its car, then binds one to the car seen now.
    pub(super) fn follow_start(&mut self, now_ms: u64, car_seen: bool, car_absent: bool) -> bool {
        let start = self
            .start
            .filter(|start| !car_absent && start.is_live(now_ms))
            .map(|start| if car_seen { ManualStart::Seen } else { start });
        self.put_start(start)
    }

    pub(super) fn end_start(&mut self) -> bool {
        self.put_start(None)
    }

    /// The start just given waits for a wake that Nova sends.
    pub(super) fn start_waits_for_wake(&mut self) {
        self.start_unsent = true;
    }

    pub(super) fn start_wake_sent(&mut self) {
        self.start_unsent = false;
    }

    /// A factory reset begins: whether the start is one whose wake Nova has not sent.
    pub(super) fn start_is_unsent(&self) -> bool {
        self.start_unsent
    }

    /// Every change of the session limit goes through here; `rev` + 1 if it is one.
    fn put_session_limit(&mut self, limit: Option<SessionLimit>) -> bool {
        let changed = self.session_limit != limit;
        if changed {
            self.session_limit = limit;
            self.rev = self.rev.wrapping_add(1);
        }
        changed
    }

    /// A valid `value`, counted from the session as it is now.
    pub(super) fn set_session_limit(
        &mut self,
        value: LimitValue,
        session: Option<Session>,
    ) -> bool {
        self.put_session_limit(Some(SessionLimit::new(value, session)))
    }

    pub(super) fn end_session_limit(&mut self) -> bool {
        self.put_session_limit(None)
    }

    /// No vehicle at the first presence known since boot, and no session to end: a limit that a
    /// session began to count, or reached, or by a value of the car and set with one connected, ends
    /// as if Nova had seen the car leave. One set before a plug-in goes on waiting for it (design D4).
    pub(super) fn end_limit_of_a_past_session(&mut self) -> bool {
        let past = |limit: SessionLimit| limit.reached || limit.from > 0;
        self.session_limit.is_some_and(past) && self.end_session_limit()
    }

    /// What a resume does: a limit still counting stays.
    pub(super) fn end_reached_limit(&mut self) -> bool {
        self.session_limit_reached() && self.end_session_limit()
    }

    pub(super) fn session_limit_reached(&self) -> bool {
        self.session_limit.is_some_and(|limit| limit.reached)
    }

    /// The session limit is reached once the session has counted all of it, or the car got there.
    pub(super) fn follow_session(&mut self, session: Option<Session>, vehicle: &Vehicle) -> bool {
        let mut limit = self.session_limit;
        if let Some(limit) = &mut limit {
            limit.follow(session, vehicle);
        }
        self.put_session_limit(limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(permanent_ma: u32, temporary: Option<TemporarySetting>) -> UserSettings {
        UserSettings {
            mode: Mode::Normal,
            permanent_ma,
            temporary,
        }
    }

    #[test]
    fn clamp_bounds_and_counts_a_change_once() {
        let (u, clamped) = UserState::restored(settings(40_000, None), 32_000);
        assert!(clamped);
        assert_eq!((u.settings.permanent_ma, u.rev), (32_000, 1));
        let (u, clamped) = UserState::restored(settings(16_000, None), 0);
        assert!(clamped);
        assert_eq!(u.settings.permanent_ma, MIN_LIMIT_MA);
        let (u, clamped) = UserState::restored(settings(16_000, None), 32_000);
        assert!(!clamped);
        assert_eq!(u.rev, 0);
    }

    #[test]
    fn restored_raising_limit_is_dropped_and_a_lowering_one_kept() {
        let t = |limit_ma| TemporarySetting {
            limit_ma,
            set_at_unix_s: PLAUSIBLE_UNIX_S,
            until_unix_s: PLAUSIBLE_UNIX_S + 3600,
        };
        let (u, clamped) = UserState::restored(settings(16_000, Some(t(32_000))), 32_000);
        assert!(!clamped);
        assert_eq!((u.settings.temporary, u.rev), (None, 1));
        assert_eq!(u.limit().effective_ma(0), 16_000);
        let (u, _) = UserState::restored(settings(16_000, Some(t(10_000))), 32_000);
        assert_eq!((u.settings.temporary, u.rev), (Some(t(10_000)), 0));
        // Clamped first: a raising limit above the new installer maximum still raises.
        let (u, clamped) = UserState::restored(settings(10_000, Some(t(40_000))), 32_000);
        assert!(clamped);
        assert_eq!(u.settings.temporary, None);
    }

    #[test]
    fn corrupt_restored_record_is_capped_at_the_longest_duration() {
        let t = TemporarySetting {
            limit_ma: 10_000,
            set_at_unix_s: PLAUSIBLE_UNIX_S,
            until_unix_s: u64::MAX,
        };
        let (mut u, _) = UserState::restored(settings(32_000, Some(t)), 32_000);
        assert!(!u.set_wall_clock(1000, PLAUSIBLE_UNIX_S));
        assert_eq!(u.until_ms(), Some(1000 + u64::from(TEMPORARY_MAX_S) * 1000));
    }

    #[test]
    fn wall_clock_far_in_the_future_does_not_overflow() {
        let mut u = UserState::restored(settings(32_000, None), 32_000).0;
        u.set_wall_clock(0, u64::MAX);
        assert_eq!(
            u.set_temporary(u64::MAX, 10_000, 60, 32_000),
            Ok(true),
            "saturating arithmetic"
        );
    }
}
