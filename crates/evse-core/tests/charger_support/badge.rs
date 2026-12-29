//! Permission by badge as it must be (change `m4-rfid`): from the taps, the edits of the list, the
//! accepted commands, the frames, and the car and the boots of the fake controller, never from the
//! grant or the session of the core. It follows a run once a test calls
//! [`ChargerHarness::set_access`].
//!
//! After every exchange the gate "RFID access required" is closed exactly when this model has no
//! permission, and no `$FE` leaves without one, Nova's or the console's, nor a `$SB` of Nova's that is
//! no unlock. A tap has the effect of the table of design D2, no other, and changes no cap.
//!
//! What only the controller knows, a car that leaves or an unheard boot, ends a permission once Nova
//! has read it: not before it happened, and [`READ_IN_MS`] of readings after it at the latest.
//! In between the model follows the gate.
use super::*;
use evse_core::charger::{BadgeTap, ChargerState, RfidAccess, RfidInput, RfidPolicy, TapEffect};

const LAST_MS: u64 = 60_000;
const TAP_AGE_MS: u64 = 1_000;
const READER_AGE_MS: u64 = 10_000;
/// Two `$GS`, their replies, and what goes before them.
const READ_IN_MS: u64 = 16_000;
/// A `$GS` is read this often on a line that works.
const READ_EVERY_MS: u64 = 6_000;

#[derive(Clone, Copy, Debug)]
struct Permission {
    /// `None`: a remote Resume.
    badge: Option<u8>,
    at_ms: u64,
    wake_sent: bool,
    /// The boots and the departures before it. A departure is before it once Nova has read the car
    /// absent: the driver who taps then is the next one.
    boots: u32,
    /// Nova may learn only after the start of a boot before it, which ends it then.
    boot_unread: bool,
    departures: u32,
    /// Nova may have read a car since.
    maybe_seen: bool,
    /// How long Nova could read a car since.
    seen_ms: u64,
}

impl Permission {
    fn surely_seen(&self) -> bool {
        self.seen_ms >= READ_IN_MS
    }
}

/// What the fake controller lived through, and for how long Nova could read it.
#[derive(Clone, Copy, Debug, Default)]
struct Truth {
    now_ms: u64,
    /// The last car that its frames could tell of.
    car: Option<bool>,
    departures: u32,
    absent_ms: u64,
    boots: u32,
    booted_ms: u64,
    /// The boot lock is set.
    locked: bool,
    /// The last boot found the lock set, and the link went down since. If its report was lost too,
    /// nothing tells Nova of it.
    boot_changed_nothing: bool,
    boot_hidden: bool,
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
    truth: Truth,
    /// The latest resume decision is a badge start.
    starting: bool,
    /// The last reading, and whether a wake sent or begun before it may still close the relay.
    read: Option<Observed<u8>>,
    wake_unread: bool,
    /// The state that Nova held when it read the last boot report.
    pub(super) boot_read: Option<Observed<u8>>,
    /// A `$FE` waited for its reply after the last call, and the last chunk had its `$AT` before a
    /// reply: that state may be older than the wake.
    waited: bool,
    pub(super) at_first: bool,
    pub started: usize,
    pub stopped: usize,
    pub remote: usize,
    /// Permissions that ended because the vehicle left.
    pub left: usize,
    /// Wakes sent for a badge.
    pub woken: usize,
    /// Starts of the holder that a gate refused.
    pub refused: usize,
}

impl Default for Badges {
    fn default() -> Badges {
        Badges {
            policy: RfidPolicy::FREE,
            followed: false,
            reader: true,
            polled_at_ms: None,
            permission: None,
            truth: Truth::default(),
            starting: false,
            read: None,
            wake_unread: false,
            boot_read: None,
            waited: false,
            at_first: false,
            started: 0,
            stopped: 0,
            remote: 0,
            left: 0,
            woken: 0,
            refused: 0,
        }
    }
}

impl Badges {
    pub fn policy(&self) -> RfidPolicy {
        self.policy
    }

    pub fn is_followed(&self) -> bool {
        self.followed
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
        self.read = None;
        self.wake_unread = false;
        self.waited = false;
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

    /// A `$FE` or a `$SB` left, whoever sent it.
    pub(super) fn wake_begins(&mut self) {
        self.wake_unread = true;
    }

    /// The outcome of a wake is a reading after its reply, but neither the 0x00 on the way nor a
    /// fault, which ends through 0x00 too.
    fn follow_reading(&mut self, read: Option<Observed<u8>>, last: Option<RunCommand>) {
        let waits = last.is_some_and(|c| c.op == RunOp::Enable && c.outcome == RunOutcome::Pending);
        let waited = core::mem::replace(&mut self.waited, waits);
        let wake_waits = waits || (waited && self.at_first);
        if read == self.read {
            return;
        }
        // A sleep read before the end of the boot says nothing of what comes after it.
        let before = core::mem::replace(&mut self.read, read)
            .filter(|o| self.boot_read != Some(*o))
            .map(|o| o.value);
        match read.map(|o| o.value) {
            Some(0x01..=0x03 | 0xFE) if !wake_waits => self.wake_unread = false,
            Some(0x04..=0x11) => self.wake_unread = true,
            Some(0x00) if before == Some(0xFE) => self.wake_unread = true,
            _ => {}
        }
    }

    /// Time went by, in which Nova read the controller or not.
    fn follow_controller(&mut self, ctl: &FakeController, now_ms: u64, reads: bool, down: bool) {
        let t = &mut self.truth;
        let ms = now_ms.saturating_sub(core::mem::replace(&mut t.now_ms, now_ms));
        let ms = if reads { ms } else { 0 };
        t.booted_ms += ms;
        if core::mem::replace(&mut t.boots, ctl.boots) != ctl.boots {
            t.booted_ms = 0;
            t.boot_changed_nothing = t.locked;
            t.boot_hidden = false;
        }
        t.locked = ctl.boot_locked;
        t.boot_hidden |= t.boot_changed_nothing && down;
        if down {
            // The readings that confirm an unplug count from the next resync.
            t.absent_ms = 0;
        }
        let Some(there) = tells_a_car(ctl) else {
            return;
        };
        let was_there = t.car.replace(there);
        t.absent_ms += ms;
        if !there && was_there == Some(true) {
            t.departures += 1;
            t.absent_ms = 0;
        }
        if let Some(p) = self.permission.as_mut().filter(|_| there) {
            p.maybe_seen = true;
            p.seen_ms += if was_there == Some(true) { ms } else { 0 };
        }
    }

    /// A late `$AT` told of a car that has gone since: Nova has its departure to read again.
    pub(super) fn follow_late_car(&mut self) {
        let t = &self.truth;
        if let Some(p) = self.permission.as_mut().filter(|_| t.car == Some(false)) {
            p.maybe_seen = true;
            p.departures = p.departures.min(t.departures.saturating_sub(1));
        }
    }

    fn may_have_ended(&self, p: &Permission) -> bool {
        let t = &self.truth;
        (t.now_ms.saturating_sub(p.at_ms) >= LAST_MS && !p.surely_seen())
            || t.departures != p.departures
            || t.boots != p.boots
            || p.boot_unread
    }

    fn has_ended(&self, p: &Permission) -> bool {
        let t = &self.truth;
        let left = t.departures != p.departures
            && t.car == Some(false)
            && t.absent_ms >= READ_IN_MS
            && p.surely_seen();
        (t.now_ms.saturating_sub(p.at_ms) >= LAST_MS && !p.maybe_seen)
            || left
            || (t.boots != p.boots && t.booted_ms >= READ_IN_MS && !t.boot_hidden)
    }

    fn follow_gate(&mut self, closed: bool) {
        let Some(p) = self.permission.filter(|p| closed && self.may_have_ended(p)) else {
            return;
        };
        self.left += usize::from(p.maybe_seen && self.truth.departures != p.departures);
        self.permission = None;
    }
}

/// An `$AT` that is not the last one of `bytes` tells of a car: the state after them does not show it.
pub(super) fn car_before_the_last_at(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    let tells = |at: &str| {
        let fields: Vec<_> = at.split([' ', '^', '\r']).collect();
        let vflags = fields.get(3).and_then(|v| u16::from_str_radix(v, 16).ok());
        match fields[0] {
            "02" | "03" => true,
            "fe" => vflags.is_some_and(|v| v & 0x0100 != 0),
            _ => false,
        }
    };
    let ats: Vec<_> = text.split("$AT ").skip(1).collect();
    ats.iter().rev().skip(1).any(|at| tells(at))
}

/// The car as the frames of the controller tell it, by the rule of the presence.
fn tells_a_car(ctl: &FakeController) -> Option<bool> {
    let there = matches!(ctl.awake_state, 0x02 | 0x03);
    match ctl.state {
        _ if ctl.boot_locked => None,
        0x01..=0x03 => Some(there),
        0xFE => Some(there && ctl.ev_flag),
        _ => None,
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
        assert_eq!(
            effect,
            self.effect_of(slot, at_ms, &before, effect),
            "{slot} of {at_ms} at {now}: {before:?}, {:?}",
            self.badges
        );
        match effect {
            TapEffect::Started => {
                self.give(Some(slot), at_ms, &before);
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
                let holder = self.badges.permission.and_then(|p| p.badge);
                self.badges.refused += usize::from(self.badges.needed() && holder == Some(slot));
            }
        }
        self.drain_events();
        effect
    }

    /// The table of design D2, from what the harness gave and the other gates before the tap. `seen`:
    /// the effect, for the one case where two are right.
    fn effect_of(&self, slot: u8, at_ms: u64, before: &ChargerState, seen: TapEffect) -> TapEffect {
        let now = self.now;
        if !self.badges.needed() || slot >= 16 {
            return TapEffect::Ignored;
        }
        let read = self.ch.link().snapshot().state;
        let fresh = read.is_some_and(|o| now.saturating_sub(o.observed_at_ms) <= 15_000);
        let read = read.map(|o| o.value);
        let waits = [
            Gate::Rfid,
            Gate::SessionLimit,
            Gate::Schedule,
            Gate::BelowMinimum,
        ];
        let refused = !waits
            .into_iter()
            .fold(before.closed, Gates::without)
            .is_empty()
            || read == Some(0xFF);
        let start = if refused {
            TapEffect::Ignored
        } else {
            TapEffect::Started
        };
        let may_start = self.health() == Health::Up
            && fresh
            && !self.local_resume_held
            && now.saturating_sub(at_ms) <= TAP_AGE_MS
            && self.badges.reader_works(now);
        let Some(p) = self.badges.permission else {
            return if may_start { start } else { TapEffect::Ignored };
        };
        if p.badge.is_some_and(|badge| badge != slot) {
            return TapEffect::Ignored;
        }
        let asleep = matches!(read, Some(0x00 | 0xFE)) && !self.badges.wake_unread;
        // Nova may hold an external stop that was none, or a user pause that a press ended, when a
        // sleep or a wake has two explanations, and shows it: the driver acts on what is shown.
        let only_a_resume = matches!(before.status, EXTERNAL | BY_USER)
            || self.user_pause_truth().is_some()
            || self.external_stop_held()
            || self.limit.reached();
        // Mode Off hides a user pause that Nova may still hold. It refuses the start of such a tap.
        let hidden = before.status == by_nova(PauseCause::ModeOff);
        if may_start && asleep && only_a_resume {
            start
        } else if may_start && asleep && hidden && seen == TapEffect::Ignored {
            seen
        } else {
            TapEffect::Stopped
        }
    }

    /// `before`: the state that the start found.
    fn give(&mut self, badge: Option<u8>, at_ms: u64, before: &ChargerState) {
        let t = self.badges.truth;
        let read_absent = before.vehicle_connected == Some(false);
        let unread_departure = t.car == Some(false) && !read_absent;
        self.badges.permission = Some(Permission {
            badge,
            at_ms,
            wake_sent: false,
            boots: t.boots,
            boot_unread: t.boots > 0 && t.booted_ms < READ_IN_MS,
            departures: t.departures - u32::from(unread_departure && t.departures > 0),
            maybe_seen: !read_absent,
            // The vehicle of a remote start is read already.
            seen_ms: if badge.is_none() { READ_IN_MS } else { 0 },
        });
    }

    /// A Resume was accepted. `before`: the state it found.
    pub(super) fn judge_remote_start(&mut self, before: &ChargerState) {
        if !self.badges.missing() {
            return;
        }
        let (now, t) = (self.now, self.badges.truth);
        assert!(
            self.badges.policy.remote_start
                && self.badges.reader_works(now)
                && before.vehicle_connected == Some(true)
                && (t.car == Some(true) || t.absent_ms < READ_IN_MS)
                && !self.local_resume_held,
            "a remote start at {now} from {before:?}, {:?}",
            self.badges
        );
        self.give(None, now, before);
        self.badges.remote += 1;
    }

    /// After every call into the charger.
    pub(super) fn follow_badges(&mut self, state: &ChargerState) {
        let snapshot = self.ch.link().snapshot();
        let read = snapshot.state;
        let last = snapshot.run_command;
        let recent =
            read.is_some_and(|o| self.now.saturating_sub(o.observed_at_ms) <= READ_EVERY_MS);
        let reads = recent && !self.ctl.mute && self.health() == Health::Up;
        let down = self.health() == Health::Down;
        self.badges.follow_reading(read, last);
        self.badges
            .follow_controller(&self.ctl, self.now, reads, down);
        if state.vehicle_connected == Some(true) {
            self.badges.follow_late_car();
        }
        self.badges.follow_gate(state.closed.contains(Gate::Rfid));
    }

    /// Once nothing is left to send.
    pub(super) fn check_access(&self) {
        if !self.badges.followed {
            return;
        }
        let closed = self.ch.state(self.now).closed.contains(Gate::Rfid);
        let given = self.badges.permission;
        let what = || format!("at {}: {:?}", self.now, self.badges);
        assert_eq!(closed, self.badges.missing(), "{}", what());
        assert!(
            closed || !given.is_some_and(|p| self.badges.has_ended(&p)),
            "outlived {}",
            what()
        );
    }
}
