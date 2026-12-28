//! Permission by badge (change `m4-rfid`, design D2 to D4, D7): the policy that core 0 shares, and
//! one volatile grant.
//!
//! Owner: the [`Charger`](super::Charger), single task. Core 0 reads and matches the badges and
//! shares plain data ([`RfidInput`]); nothing here waits for it. Access starts closed
//! ([`RfidPolicy::default`]) and only a readable record opens it. The grant lives in RAM: a restart
//! of Nova forgets it. A link cut, a stale state and a failed reader keep it; what else ends it is
//! told by each method that drops it.

/// A grant given with no vehicle lasts for ages under this.
pub const GRANT_MS: u64 = 60_000;
/// Oldest tap that may start a charge. A stop is never too old.
pub const TAP_MAX_AGE_MS: u64 = 1_000;
/// The reader failed once its last completed poll is older than this.
pub const READER_MAX_SILENCE_MS: u64 = 10_000;
/// Fixed places of the badge list, one bit each in [`RfidInput::revoked`].
pub const BADGE_SLOTS: u8 = 16;

/// The stored access settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RfidPolicy {
    /// Core 0 moves it when `required` or `record_ok` changes, and at no other edit: a change made and
    /// undone between two turns still drops the grant.
    pub required_rev: u32,
    /// Moves when `remote_start` changes, and at no other edit: the same for a remote grant.
    pub remote_start_rev: u32,
    /// The record was read, or there is none. An unreadable one requires a badge that nobody has.
    pub record_ok: bool,
    pub required: bool,
    /// A remote Resume may stand for a badge.
    pub remote_start: bool,
}

impl RfidPolicy {
    /// No stored record: free access.
    pub const FREE: RfidPolicy = RfidPolicy {
        required_rev: 0,
        remote_start_rev: 0,
        record_ok: true,
        required: false,
        remote_start: false,
    };

    fn needs_badge(&self) -> bool {
        self.required || !self.record_ok
    }

    /// The requirement changed since `old`, maybe to and fro: no grant outlives it.
    fn requirement_changed(&self, old: &RfidPolicy) -> bool {
        (self.required_rev, self.required, self.record_ok)
            != (old.required_rev, old.required, old.record_ok)
    }

    /// Remote start changed since `old`, maybe to and fro: only a remote grant depends on it.
    fn remote_start_changed(&self, old: &RfidPolicy) -> bool {
        (self.remote_start_rev, self.remote_start) != (old.remote_start_rev, old.remote_start)
    }
}

/// Before the record is read: closed, and nothing can open it.
impl Default for RfidPolicy {
    fn default() -> RfidPolicy {
        RfidPolicy {
            required_rev: 0,
            remote_start_rev: 0,
            record_ok: false,
            required: true,
            remote_start: false,
        }
    }
}

/// A known badge presented, by its place in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadgeTap {
    pub slot: u8,
    pub at_ms: u64,
}

/// What core 0 shares, taken by core 1 under one lock. The policy and the revoked slots are applied
/// before the tap: a tap is later than any edit of the list, which clears the one before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RfidInput {
    pub policy: RfidPolicy,
    /// When the last poll of the reader completed; `None`: none since boot.
    pub polled_at_ms: Option<u64>,
    /// Slots whose badge was removed since the last call. A new badge may be there already.
    pub revoked: u16,
    /// Given once.
    pub tap: Option<BadgeTap>,
}

/// What a tap did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapEffect {
    /// Permission given, and a start requested: at once, after the minimum off time, or when the
    /// mode and the protections allow it.
    Started,
    /// Permission ended.
    Stopped,
    /// Nothing changed: access free, another driver's charge, or a start refused.
    Ignored,
}

/// The access as shown to users.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RfidAccess {
    Free,
    Granted,
    Waiting,
    /// No permission, and the reader cannot give one.
    ReaderError,
    /// No permission, and the settings cannot be read.
    SettingsError,
}

/// The reader works, by the one rule of both cores. A time later than `now_ms` has age 0.
pub fn reader_ready(polled_at_ms: Option<u64>, now_ms: u64) -> bool {
    polled_at_ms.is_some_and(|at| now_ms.saturating_sub(at) <= READER_MAX_SILENCE_MS)
}

/// Who may stop the charge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Holder {
    Badge(u8),
    /// Any known badge may.
    Remote,
}

#[derive(Clone, Copy, Debug)]
struct Grant {
    holder: Holder,
    at_ms: u64,
    /// A vehicle was seen in time: the grant lasts until it leaves.
    bound: bool,
    /// Nova sent the wake of the latest start.
    wake_sent: bool,
}

impl Grant {
    fn is_live(&self, now_ms: u64) -> bool {
        self.bound || now_ms.saturating_sub(self.at_ms) < GRANT_MS
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Access {
    policy: RfidPolicy,
    polled_at_ms: Option<u64>,
    grant: Option<Grant>,
}

impl Access {
    /// The policy as stored, at boot: no grant exists.
    pub(super) fn restored(policy: RfidPolicy) -> Access {
        Access {
            policy,
            ..Access::default()
        }
    }

    /// Takes all but the tap. Whether the gate may have moved.
    pub(super) fn take(&mut self, input: &RfidInput) -> bool {
        self.polled_at_ms = input.polled_at_ms;
        let changed = input.policy.requirement_changed(&self.policy);
        let remote_changed = input.policy.remote_start_changed(&self.policy);
        self.policy = input.policy;
        let revoked = self.grant.is_some_and(|grant| match grant.holder {
            Holder::Badge(slot) => input.revoked & slot_bit(slot) != 0,
            Holder::Remote => remote_changed,
        });
        let moved = changed || revoked;
        if moved {
            self.grant = None;
        }
        moved
    }

    /// The gate is closed at `now_ms`.
    pub(super) fn needs_badge(&self, now_ms: u64) -> bool {
        self.policy.needs_badge() && self.live(now_ms).is_none()
    }

    pub(super) fn is_free(&self) -> bool {
        !self.policy.needs_badge()
    }

    /// The reader works, and the list it is matched with was read.
    pub(super) fn can_read_badges(&self, now_ms: u64) -> bool {
        self.policy.record_ok && reader_ready(self.polled_at_ms, now_ms)
    }

    pub(super) fn remote_may_grant(&self, now_ms: u64) -> bool {
        self.policy.remote_start && self.can_read_badges(now_ms)
    }

    pub(super) fn holder(&self, now_ms: u64) -> Option<Holder> {
        self.live(now_ms).map(|grant| grant.holder)
    }

    pub(super) fn shown(&self, now_ms: u64) -> RfidAccess {
        if self.is_free() {
            RfidAccess::Free
        } else if self.live(now_ms).is_some() {
            RfidAccess::Granted
        } else if !self.policy.record_ok {
            RfidAccess::SettingsError
        } else if !self.can_read_badges(now_ms) {
            RfidAccess::ReaderError
        } else {
            RfidAccess::Waiting
        }
    }

    /// When the grant ends if no vehicle comes.
    pub(super) fn expires_at_ms(&self) -> Option<u64> {
        let grant = self.grant.filter(|grant| !grant.bound)?;
        Some(grant.at_ms.saturating_add(GRANT_MS))
    }

    /// A start is accepted: it gives the permission, or takes over the one there is. Only a vehicle
    /// seen now holds it: the one before may be leaving.
    pub(super) fn grant(&mut self, holder: Holder, at_ms: u64, vehicle_seen: bool) {
        self.grant = Some(Grant {
            holder,
            at_ms,
            bound: vehicle_seen,
            wake_sent: false,
        });
    }

    /// Ends an expired grant, then binds one to the vehicle seen now.
    pub(super) fn follow(&mut self, now_ms: u64, vehicle_seen: bool) {
        self.grant = self.live(now_ms).map(|grant| Grant {
            bound: grant.bound || vehicle_seen,
            ..grant
        });
    }

    /// The vehicle left. A tap made for the next one keeps its time.
    pub(super) fn vehicle_left(&mut self) {
        self.grant = self.grant.filter(|grant| !grant.bound);
    }

    /// Stopped at the reader, or the controller rebooted.
    pub(super) fn revoke(&mut self) {
        self.grant = None;
    }

    /// A factory reset begins: ends a grant whose wake Nova has not sent. Whether there was one.
    pub(super) fn revoke_unsent(&mut self) -> bool {
        let unsent = self.grant.is_some_and(|grant| !grant.wake_sent);
        if unsent {
            self.grant = None;
        }
        unsent
    }

    pub(super) fn wake_sent(&mut self) {
        if let Some(grant) = &mut self.grant {
            grant.wake_sent = true;
        }
    }

    fn live(&self, now_ms: u64) -> Option<Grant> {
        self.grant.filter(|grant| grant.is_live(now_ms))
    }
}

/// 0 for a slot that does not exist.
fn slot_bit(slot: u8) -> u16 {
    1u16.checked_shl(slot.into()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUIRED: RfidPolicy = RfidPolicy {
        required_rev: 1,
        remote_start_rev: 1,
        record_ok: true,
        required: true,
        remote_start: true,
    };

    const REQUIRED_AGAIN: RfidPolicy = RfidPolicy {
        required_rev: 3,
        ..REQUIRED
    };
    const REMOTE_AGAIN: RfidPolicy = RfidPolicy {
        remote_start_rev: 3,
        ..REQUIRED
    };
    const REMOTE_OFF: RfidPolicy = RfidPolicy {
        remote_start: false,
        remote_start_rev: 2,
        ..REQUIRED
    };

    fn granted(holder: Holder) -> Access {
        let mut access = Access::restored(REQUIRED);
        access.grant(holder, 1_000, false);
        access
    }

    #[test]
    fn closed_until_the_record_is_read() {
        let access = Access::default();
        assert!(access.needs_badge(0) && !access.remote_may_grant(0));
        assert_eq!(access.shown(0), RfidAccess::SettingsError);
        let access = Access::restored(RfidPolicy::FREE);
        assert!(!access.needs_badge(0));
        assert_eq!(access.shown(0), RfidAccess::Free);
        // The flags of a record that cannot be read are not believed.
        let access = Access::restored(RfidPolicy {
            record_ok: false,
            ..RfidPolicy::FREE
        });
        assert!(access.needs_badge(0));
    }

    #[test]
    fn a_grant_expires_at_60_s_unless_a_vehicle_was_seen_before() {
        let mut access = granted(Holder::Badge(3));
        access.follow(60_999, false);
        assert!(!access.needs_badge(60_999));
        assert_eq!(access.expires_at_ms(), Some(61_000));
        // Judged before binding.
        let mut late = access;
        assert!(late.needs_badge(61_000));
        late.follow(61_000, true);
        assert!(late.needs_badge(61_000));
        access.follow(60_999, true);
        assert!(!access.needs_badge(u64::MAX));
        assert_eq!(access.expires_at_ms(), None);
    }

    /// The other core may have read its clock later than this one.
    #[test]
    fn a_time_later_than_now_has_age_0() {
        let mut access = granted(Holder::Remote);
        access.follow(0, false);
        assert!(!access.needs_badge(0));
        assert!(reader_ready(Some(5), 0));
        assert!(reader_ready(Some(5), 10_005));
        assert!(!reader_ready(Some(5), 10_006));
        assert!(!reader_ready(None, 0));
    }

    #[test]
    fn only_a_bound_grant_leaves_with_the_vehicle() {
        let mut access = granted(Holder::Badge(3));
        access.vehicle_left();
        assert!(!access.needs_badge(2_000));
        access.follow(2_000, true);
        access.vehicle_left();
        assert!(access.needs_badge(2_000));
    }

    #[test]
    fn an_edit_ends_the_grant_it_concerns() {
        let input = RfidInput {
            policy: REQUIRED,
            ..RfidInput::default()
        };
        for (holder, revoked, policy, ends) in [
            (Holder::Badge(3), 1 << 3, REQUIRED, true),
            (Holder::Badge(3), !(1 << 3), REQUIRED, false),
            (Holder::Badge(15), 1 << 15, REQUIRED, true),
            // No such slot: no bit, and no panic.
            (Holder::Badge(16), u16::MAX, REQUIRED, false),
            (Holder::Badge(u8::MAX), u16::MAX, REQUIRED, false),
            (Holder::Remote, u16::MAX, REQUIRED, false),
            // Off then on again between two turns.
            (Holder::Badge(3), 0, REQUIRED_AGAIN, true),
            (Holder::Remote, 0, REQUIRED_AGAIN, true),
            (Holder::Badge(3), 0, REMOTE_AGAIN, false),
            (Holder::Remote, 0, REMOTE_AGAIN, true),
            (Holder::Badge(3), 0, REMOTE_OFF, false),
            (Holder::Remote, 0, REMOTE_OFF, true),
        ] {
            let mut access = granted(holder);
            let moved = access.take(&RfidInput {
                policy,
                revoked,
                ..input
            });
            assert_eq!(moved, ends, "{holder:?} {revoked:#x} {policy:?}");
            assert_eq!(access.needs_badge(1_000), ends);
        }
    }

    #[test]
    fn a_reset_ends_only_a_grant_whose_wake_is_not_sent() {
        let mut access = granted(Holder::Badge(3));
        access.wake_sent();
        assert!(!access.revoke_unsent());
        assert!(!access.needs_badge(1_000));
        // A new start under the same permission.
        access.grant(Holder::Badge(3), 2_000, false);
        assert!(access.revoke_unsent());
        assert!(access.needs_badge(2_000));
        assert!(!access.revoke_unsent());
    }

    #[test]
    fn a_new_start_changes_the_holder_and_is_for_the_vehicle_seen_now() {
        for seen in [true, false] {
            let mut access = granted(Holder::Remote);
            access.follow(1_000, true);
            access.grant(Holder::Badge(7), 2_000, seen);
            assert_eq!(access.holder(2_000), Some(Holder::Badge(7)));
            assert_eq!(access.expires_at_ms(), (!seen).then_some(62_000));
            // The unplug under way, if any, is of the vehicle before.
            access.vehicle_left();
            assert_eq!(access.needs_badge(2_000), seen);
        }
    }

    #[test]
    fn a_reader_error_shows_only_without_a_permission() {
        let mut access = granted(Holder::Badge(3));
        assert_eq!(access.shown(1_000), RfidAccess::Granted);
        access.revoke();
        assert_eq!(access.shown(1_000), RfidAccess::ReaderError);
        let _ = access.take(&RfidInput {
            policy: REQUIRED,
            polled_at_ms: Some(1_000),
            ..RfidInput::default()
        });
        assert_eq!(access.shown(11_000), RfidAccess::Waiting);
        assert_eq!(access.shown(11_001), RfidAccess::ReaderError);
    }
}
