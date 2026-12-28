//! Permission by badge as it must be (change `m4-rfid`): from the taps, the edits of the list, the
//! accepted commands, the readings and the frames, never from the grant of the core. It follows a run
//! once a test calls [`ChargerHarness::set_access`].
//!
//! After every exchange the gate "RFID access required" is closed exactly when this model has no
//! permission, and no `$FE` leaves without one, Nova's or the console's, nor a `$SB` of Nova's that is
//! no unlock. A tap changes no cap.
use super::*;
use evse_core::charger::{BadgeTap, ChargerState, RfidAccess, RfidInput, RfidPolicy, TapEffect};

const LAST_MS: u64 = 60_000;
const TAP_AGE_MS: u64 = 1_000;
const READER_AGE_MS: u64 = 10_000;

#[derive(Clone, Copy, Debug)]
struct Permission {
    /// `None`: a remote Resume.
    badge: Option<u8>,
    at_ms: u64,
    /// The plug-ins counted when the vehicle was seen.
    vehicle: Option<u32>,
    wake_sent: bool,
}

#[derive(Clone, Debug)]
pub struct Badges {
    policy: RfidPolicy,
    /// A test uses badges.
    followed: bool,
    /// The reader answers: a poll completes at each control turn.
    pub reader: bool,
    polled_at_ms: Option<u64>,
    permission: Option<Permission>,
    /// The latest resume decision is a badge start.
    starting: bool,
    pub started: usize,
    pub stopped: usize,
    pub remote: usize,
    /// Permissions that ended because the vehicle left.
    pub left: usize,
    /// Wakes sent for a badge.
    pub woken: usize,
}

impl Default for Badges {
    fn default() -> Badges {
        Badges {
            policy: RfidPolicy::FREE,
            followed: false,
            reader: true,
            polled_at_ms: None,
            permission: None,
            starting: false,
            started: 0,
            stopped: 0,
            remote: 0,
            left: 0,
            woken: 0,
        }
    }
}

impl Badges {
    pub fn policy(&self) -> RfidPolicy {
        self.policy
    }

    fn needed(&self) -> bool {
        self.followed && (self.policy.required || !self.policy.record_ok)
    }

    pub fn missing(&self) -> bool {
        self.needed() && self.permission.is_none()
    }

    pub fn is_given(&self) -> bool {
        self.permission.is_some()
    }

    fn reader_works(&self, now_ms: u64) -> bool {
        self.policy.record_ok
            && self
                .polled_at_ms
                .is_some_and(|at| now_ms.saturating_sub(at) <= READER_AGE_MS)
    }

    /// Another decision than a badge start.
    pub(super) fn other_resume(&mut self) {
        self.starting = false;
    }

    /// The current below 6 A keeps the badge start, whatever else only waits.
    pub(super) fn start_waits(&self, closed: Gates) -> bool {
        let others = closed.without(Gate::Schedule).without(Gate::SessionLimit);
        self.starting && others.iter().eq([Gate::BelowMinimum])
    }

    pub(super) fn restart(&mut self) {
        self.permission = None;
        self.polled_at_ms = None;
        self.starting = false;
    }

    pub(super) fn rebooted(&mut self) {
        self.permission = None;
    }

    pub(super) fn wake_sent(&mut self) {
        if let Some(p) = &mut self.permission {
            p.wake_sent = true;
            self.woken += usize::from(p.badge.is_some());
        }
    }

    pub(super) fn reset_begins(&mut self) {
        self.permission = self.permission.filter(|p| p.wake_sent);
    }

    /// After every call into the charger.
    pub(super) fn follow(&mut self, state: &ChargerState, now_ms: u64) {
        let energy = state.energy;
        let Some(p) = &mut self.permission else {
            return;
        };
        let gone = match p.vehicle {
            Some(plug_ins) => energy.presence == Some(false) || energy.plug_ins != plug_ins,
            None => now_ms.saturating_sub(p.at_ms) >= LAST_MS,
        };
        if gone {
            self.left += usize::from(p.vehicle.is_some());
            self.permission = None;
        } else if energy.settled && state.vehicle_connected == Some(true) {
            p.vehicle.get_or_insert(energy.plug_ins);
        }
    }
}

impl ChargerHarness {
    /// Core 0 stored these flags: a control turn.
    pub fn set_access(&mut self, required: bool, remote_start: bool) {
        self.set_policy(RfidPolicy {
            record_ok: true,
            required,
            remote_start,
            ..RfidPolicy::FREE
        });
    }

    /// The revisions of `policy` do not count: each moves if its flag changes.
    pub fn set_policy(&mut self, policy: RfidPolicy) {
        let old = self.badges.policy;
        let required = (policy.required, policy.record_ok) != (old.required, old.record_ok);
        let remote = policy.remote_start != old.remote_start;
        self.store_policy(policy, required.into(), remote.into());
    }

    /// The requirement was turned off and on, or on and off, between two control turns.
    pub fn flip_required(&mut self) {
        self.store_policy(self.badges.policy, 2, 0);
    }

    /// The same for remote start.
    pub fn flip_remote_start(&mut self) {
        self.store_policy(self.badges.policy, 0, 2);
    }

    fn store_policy(&mut self, policy: RfidPolicy, required_changes: u32, remote_changes: u32) {
        let badges = &mut self.badges;
        badges.policy = RfidPolicy {
            required_rev: badges.policy.required_rev + required_changes,
            remote_start_rev: badges.policy.remote_start_rev + remote_changes,
            ..policy
        };
        badges.followed = true;
        badges.permission = badges
            .permission
            .filter(|p| required_changes == 0 && (p.badge.is_some() || remote_changes == 0));
        self.inject(&[]);
    }

    /// The badge leaves the list; another one may take its place at once.
    pub fn remove_badge(&mut self, slot: u8) {
        self.badges.permission = self.badges.permission.filter(|p| p.badge != Some(slot));
        self.share_badges(1 << slot, None);
        self.pump();
    }

    /// What core 1 takes at the start of a turn and before each command.
    pub(super) fn hand_over_badges(&mut self) {
        if self.badges.followed {
            self.share_badges(0, None);
        }
    }

    fn share_badges(&mut self, revoked: u16, tap: Option<BadgeTap>) -> Option<TapEffect> {
        if self.badges.reader {
            self.badges.polled_at_ms = Some(self.now);
        }
        let input = RfidInput {
            policy: self.badges.policy,
            polled_at_ms: self.badges.polled_at_ms,
            revoked,
            tap,
        };
        self.ch.observe_rfid(self.now, &input)
    }

    pub fn access(&self) -> RfidAccess {
        self.ch.rfid_access(self.now)
    }

    /// The badge of this slot, presented now.
    pub fn tap(&mut self, slot: u8) -> TapEffect {
        self.tap_at(slot, self.now)
    }

    pub fn tap_at(&mut self, slot: u8, at_ms: u64) -> TapEffect {
        let effect = self.tap_unsent(slot, at_ms);
        self.pump();
        effect
    }

    /// No frame is taken after it.
    pub fn tap_unsent(&mut self, slot: u8, at_ms: u64) -> TapEffect {
        self.ch.handle_tick(self.now);
        self.drain_events();
        let now = self.now;
        let before = self.ch.state(now);
        let outlives_start = self.only_a_start_keeps();
        let effect = self
            .share_badges(0, Some(BadgeTap { slot, at_ms }))
            .expect("a tap has an effect");
        let after = self.ch.state(now);
        assert_eq!(
            (before.caps, before.permitted_ma, before.binding),
            (after.caps, after.permitted_ma, after.binding),
            "a tap moved a cap at {now}"
        );
        self.judge_tap(slot, at_ms, effect, &before);
        match effect {
            TapEffect::Started => {
                self.badges.permission = Some(Permission {
                    badge: Some(slot),
                    at_ms,
                    vehicle: self.badges.permission.and_then(|p| p.vehicle),
                    wake_sent: false,
                });
                self.badges.started += 1;
                self.forget_button_resumes();
                self.decision.resumed(outlives_start);
                self.limit.resumed();
                self.resumes.push(now);
                self.stop_resumes.push(now);
                self.pending_stop_resumes += 1;
                self.badges.starting = true;
            }
            TapEffect::Stopped => {
                self.badges.permission = None;
                self.badges.stopped += 1;
                self.decision.paused();
            }
            TapEffect::Ignored => {
                assert_eq!(before.closed, after.closed, "ignored at {now}");
                assert_eq!(before.status, after.status, "ignored at {now}");
            }
        }
        self.drain_events();
        effect
    }

    /// The table of design D2, from what the harness gave and the state published before the tap.
    fn judge_tap(&self, slot: u8, at_ms: u64, effect: TapEffect, before: &ChargerState) {
        let now = self.now;
        let read = self.ch.link().snapshot().state;
        let fresh = read.is_some_and(|o| now.saturating_sub(o.observed_at_ms) <= 15_000);
        let read = read.map(|o| o.value);
        let asleep = matches!(read, Some(0x00 | 0xFE));
        let waits = [
            Gate::Rfid,
            Gate::SessionLimit,
            Gate::Schedule,
            Gate::BelowMinimum,
        ];
        let refuses = waits.into_iter().fold(before.closed, Gates::without);
        let may_start = self.health() == Health::Up
            && fresh
            && !self.local_resume_held
            && now.saturating_sub(at_ms) <= TAP_AGE_MS
            && self.badges.reader_works(now);
        let given = self.badges.permission;
        let eligible = given.is_some_and(|p| p.badge.is_none_or(|badge| badge == slot));
        // Only a resume would end the pause.
        let resumes = asleep && (self.user_pause_truth().is_some() || self.limit.reached());
        let what = format!("{slot} of {at_ms} at {now}: {effect:?}, {given:?}, {before:?}");
        match effect {
            TapEffect::Started => {
                assert!(self.badges.needed() && slot < 16 && may_start, "{what}");
                assert!(refuses.is_empty() && read != Some(0xFF), "{what}");
                assert!(given.is_none() || (eligible && asleep), "{what}");
            }
            TapEffect::Stopped => {
                assert!(self.badges.needed() && eligible, "{what}");
                assert!(!may_start || !resumes || !refuses.is_empty(), "{what}");
            }
            // Never a stop that is lost.
            TapEffect::Ignored => assert!(
                !self.badges.needed() || !eligible || (may_start && asleep && !refuses.is_empty()),
                "{what}"
            ),
        }
    }

    /// A Resume was accepted. `before`: the state it found.
    pub(super) fn judge_remote_start(&mut self, before: &ChargerState) {
        if !self.badges.missing() {
            return;
        }
        let now = self.now;
        assert!(
            self.badges.policy.remote_start
                && self.badges.reader_works(now)
                && before.vehicle_connected == Some(true)
                && !self.local_resume_held,
            "a remote start at {now} from {before:?}, {:?}",
            self.badges
        );
        self.badges.permission = Some(Permission {
            badge: None,
            at_ms: now,
            vehicle: Some(before.energy.plug_ins),
            wake_sent: false,
        });
        self.badges.remote += 1;
    }

    /// Once nothing is left to send.
    pub(super) fn check_access(&self) {
        if !self.badges.followed {
            return;
        }
        let closed = self.ch.state(self.now).closed.contains(Gate::Rfid);
        assert_eq!(
            closed,
            self.badges.missing(),
            "at {}: {:?}",
            self.now,
            self.badges
        );
    }
}
