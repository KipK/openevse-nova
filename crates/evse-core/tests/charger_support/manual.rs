//! The manual start as it must be (change `m5-manual-start`): from the option and the badge policy
//! handed in, the accepted commands, the presses, the frames, and the car of the fake controller,
//! never from the start of the core. It follows a run once a test calls
//! [`ChargerHarness::set_manual_start`].
//!
//! After every exchange the gate "waiting for a manual start" is closed exactly when this model has
//! no start for a car that needs one (I2, I3, I7, I9), never together with the badge or the schedule
//! (I8), and what is to be stored follows it. No `$FE` of Nova's leaves without a start, nor a `$SB`
//! that is no unlock (I1). With the option off the gate stays open and nothing is to be stored (I6).
//!
//! What only the controller knows, a car that comes or leaves, counts once Nova may have read it, and
//! [`READ_IN_MS`] of readings later at the latest. In between the model follows the gate.
use super::badge::{cars_before_the_last_at, tells_a_car, READ_IN_MS};
use super::*;
use evse_core::charger::{ChargerState, WakeOptions};

/// A start without a car seen.
const UNSEEN_MS: u64 = 60_000;

#[derive(Clone, Copy, Debug)]
struct Given {
    /// The 60 s run from one of the two: a start that may have been there already is not extended.
    first_ms: u64,
    last_ms: u64,
    /// Nova saw the car: no 60 s.
    seen: bool,
    maybe_seen: bool,
    /// How long Nova could read a car since.
    seen_ms: u64,
    /// Nova may have read the absence of the car since the gate last told of the start.
    maybe_absent: bool,
    /// The 60 s may have passed without a car since then.
    maybe_late: bool,
    /// How long Nova could read no car, up to now.
    absent_ms: u64,
    /// By a Resume or a press whose wake did not leave.
    unsent: bool,
}

impl Given {
    fn is_surely_seen(&self) -> bool {
        self.seen || self.seen_ms >= READ_IN_MS
    }

    fn is_late(&self, now: u64) -> bool {
        !self.is_surely_seen() && now.saturating_sub(self.first_ms) >= UNSEEN_MS
    }

    fn may_have_ended(&self, now: u64) -> bool {
        self.maybe_absent || self.maybe_late || self.is_late(now)
    }

    fn has_ended(&self, now: u64) -> bool {
        self.absent_ms >= READ_IN_MS
            || (!self.maybe_seen && now.saturating_sub(self.last_ms) >= UNSEEN_MS)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Starts {
    /// A test uses the option.
    followed: bool,
    option: bool,
    given: Option<Given>,
    /// How long Nova could read a car, or none, up to now. A boot and a link that is down end the
    /// second: Nova has to read the absence again.
    present_ms: u64,
    absent_ms: u64,
    boots: u32,
    now_ms: u64,
    /// The record of this run said "started" with the option off: neither used nor written.
    left_over: bool,
    /// The next restart finds this instead of the last value to store.
    pub stored_instead: Option<bool>,
    /// The other options of the page Vehicle.
    pub others: WakeOptions,
    pub by_hand: usize,
    /// By a change of the option or of the badge requirement, and by mode Normal.
    pub by_change: usize,
    pub by_mode: usize,
    pub restored: usize,
    /// Starts that ended because the car left, and because none came.
    pub left: usize,
    pub expired: usize,
    pub woken: usize,
}

impl Starts {
    pub fn is_given(&self) -> bool {
        self.given.is_some()
    }

    fn give(&mut self, now: u64, seen: bool, state: &ChargerState) {
        // Either the start before is still there, or this is a new one.
        let before = self.given;
        self.given = Some(Given {
            first_ms: before.map_or(now, |g| g.first_ms),
            last_ms: now,
            seen: seen || before.is_some_and(|g| g.seen && !g.may_have_ended(now)),
            maybe_seen: state.vehicle_connected != Some(false)
                || before.is_some_and(|g| g.maybe_seen),
            seen_ms: 0,
            maybe_absent: false,
            maybe_late: false,
            absent_ms: 0,
            unsent: false,
        });
    }

    pub(super) fn wake_sent(&mut self) {
        if let Some(given) = &mut self.given {
            self.woken += usize::from(given.unsent);
            given.unsent = false;
        }
    }

    pub(super) fn reset_begins(&mut self) {
        self.given = self.given.filter(|given| !given.unsent);
    }

    /// A press was taken back.
    pub(super) fn cancelled(&mut self) {
        self.given = None;
    }

    /// Lines that the controller sent late, read together with a newer one.
    pub(super) fn late_lines(&mut self, bytes: &[u8]) {
        let Some(given) = &mut self.given else {
            return;
        };
        for car in cars_before_the_last_at(bytes) {
            given.maybe_seen |= car;
            given.maybe_absent |= !car;
            given.absent_ms *= u64::from(!car);
        }
    }

    /// Time went by, in which Nova read the controller or not.
    fn follow_controller(&mut self, ctl: &FakeController, now: u64, reads: bool, down: bool) {
        let ms = now.saturating_sub(core::mem::replace(&mut self.now_ms, now));
        let ms = if reads { ms } else { 0 };
        let booted = core::mem::replace(&mut self.boots, ctl.boots) != ctl.boots;
        let car = tells_a_car(ctl);
        if car != Some(false) || down || booted {
            self.absent_ms = 0;
        }
        match car {
            Some(true) => self.present_ms += ms,
            Some(false) => {
                self.present_ms = 0;
                self.absent_ms += ms;
            }
            None => {}
        }
        let Some(given) = &mut self.given else {
            return;
        };
        given.maybe_late |= given.is_late(now);
        if down || booted {
            given.absent_ms = 0;
        }
        match car {
            Some(true) => {
                given.maybe_seen = true;
                given.seen_ms += ms;
                given.absent_ms = 0;
            }
            Some(false) => {
                given.maybe_absent = true;
                given.absent_ms += ms;
            }
            None => {}
        }
    }
}

impl ChargerHarness {
    /// The installer stored the option: a control turn.
    pub fn set_manual_start(&mut self, on: bool) {
        self.ch.handle_tick(self.now);
        self.drain_events();
        let was_armed = self.is_armed();
        if !self.starts.followed {
            self.starts.followed = true;
            self.starts.now_ms = self.now;
            self.starts.boots = self.ctl.boots;
        }
        if self.starts.option != on {
            self.starts.left_over = false;
            self.starts.given = None;
        }
        self.starts.option = on;
        self.wait_takes_effect(was_armed, true);
        self.inject(&[]);
    }

    /// What core 1 hands over at the start of a turn and before each command.
    pub(super) fn hand_over_options(&mut self) {
        if self.starts.followed {
            self.ch.set_wake_options(self.options());
        }
    }

    fn options(&self) -> WakeOptions {
        WakeOptions {
            manual_start: self.starts.option,
            ..self.starts.others
        }
    }

    /// The option is on and no badge is required.
    pub fn is_armed(&self) -> bool {
        self.starts.option && !self.badges.needed()
    }

    /// A car, there or not, needs a start.
    fn needs_start(&self) -> bool {
        self.is_armed() && self.ch.settings().mode == Mode::Normal
    }

    pub fn start_is_missing(&self) -> bool {
        self.needs_start() && self.starts.given.is_none()
    }

    /// The table of design D6. An absence that Nova may have read or not is told by the gate.
    pub(super) fn wait_takes_effect(&mut self, was_armed: bool, had_access: bool) {
        if was_armed || !self.is_armed() || !had_access || self.starts.absent_ms >= READ_IN_MS {
            return;
        }
        let state = self.ch.state(self.now);
        let sure = self.starts.present_ms >= READ_IN_MS;
        self.starts.give(self.now, sure, &state);
        self.starts.by_change += 1;
        if let Some(given) = &mut self.starts.given {
            given.maybe_absent |= !sure;
            // The kept presence is enough, and Nova may have one that this model does not know.
            given.maybe_seen = true;
        }
    }

    /// A Resume or a press was accepted. `before`: the state it found.
    pub(super) fn started_by_hand(&mut self, before: &ChargerState) {
        let now = self.now;
        if !self.needs_start() {
            return;
        }
        let ambiguous = self.starts.given.is_some_and(|g| g.may_have_ended(now));
        // A Resume that is held gives no start: accepted, it tells that the one before is still there.
        if self.starts.given.is_some() && (!ambiguous || self.local_resume_held) {
            return;
        }
        assert!(
            self.starts.absent_ms < READ_IN_MS && !self.local_resume_held,
            "a start at {now} from {before:?}, {:?}",
            self.starts
        );
        self.starts.give(now, false, before);
        self.starts.by_hand += 1;
        if let Some(given) = &mut self.starts.given {
            given.unsent = true;
        }
    }

    /// Mode Normal was chosen. `before`: the state it found, of this very ms.
    pub(super) fn normal_chosen(&mut self, before: &ChargerState) {
        let from_wait = matches!(before.settings.mode, Mode::Solar | Mode::Scheduled);
        let charges = before.status == ChargeStatus::Charging
            && matches!(before.requested, ControllerTarget::Run { .. });
        if from_wait && charges && self.is_armed() && self.starts.given.is_none() {
            let sure = self.starts.present_ms >= READ_IN_MS;
            self.starts.give(self.now, sure, before);
            self.starts.by_mode += 1;
        }
    }

    /// The start that the next run of Nova finds: the last value to store, written at once.
    pub(super) fn restart_starts(&mut self, ch: &mut Charger) {
        let to_store = self.ch.start_given();
        let stored = self.starts.stored_instead.take().unwrap_or(to_store);
        if !self.starts.followed {
            return;
        }
        ch.restore_start(stored);
        ch.set_wake_options(self.options());
        self.starts.absent_ms = 0;
        self.starts.present_ms = 0;
        self.starts.given = None;
        self.starts.left_over = stored && !self.starts.option;
        if stored && self.starts.option {
            let state = ch.state(self.now);
            self.starts.give(self.now, true, &state);
            self.starts.restored += 1;
        }
    }

    /// After every call into the charger.
    pub(super) fn follow_starts(&mut self, state: &ChargerState) {
        if !self.starts.followed {
            return;
        }
        let now = self.now;
        let (reads, down) = self.reading();
        self.starts.follow_controller(&self.ctl, now, reads, down);
        let needs = self.needs_start();
        let Some(given) = &mut self.starts.given else {
            return;
        };
        match state.vehicle_connected {
            Some(true) => given.maybe_seen = true,
            Some(false) => given.maybe_absent = true,
            None => {}
        }
        let may_have_ended = given.may_have_ended(now);
        if needs && state.closed.contains(Gate::ManualStart) && may_have_ended {
            self.starts.left += usize::from(given.maybe_absent && given.maybe_seen);
            self.starts.expired += usize::from(!given.maybe_absent);
            self.starts.given = None;
        }
    }

    /// Once nothing is left to send.
    pub(super) fn check_starts(&mut self) {
        if !self.starts.followed {
            return;
        }
        let now = self.now;
        let closed = self.ch.state(now).closed;
        let waits = closed.contains(Gate::ManualStart);
        let what = || format!("at {now}: {closed:?}, {:?}", self.starts);
        assert_eq!(waits, self.start_is_missing(), "{}", what());
        assert!(
            !waits || !(closed.contains(Gate::Rfid) || closed.contains(Gate::Schedule)),
            "{}",
            what()
        );
        let to_store = self.ch.start_given();
        let Some(given) = self.starts.given else {
            assert_eq!(to_store, self.starts.left_over, "{}", what());
            return;
        };
        if given.has_ended(now) {
            assert!(!waits && !self.needs_start(), "outlived {}", what());
            assert!(!to_store, "outlived {}", what());
        }
        assert!(
            to_store || !given.is_surely_seen() || given.may_have_ended(now),
            "not to be stored {}",
            what()
        );
        assert!(!to_store || given.maybe_seen || given.seen, "{}", what());
        // The gate told that the start is there, whatever Nova read.
        if self.needs_start() {
            let seen = now.saturating_sub(given.last_ms) >= UNSEEN_MS;
            if let Some(given) = &mut self.starts.given {
                given.maybe_absent = false;
                given.maybe_late = false;
                given.seen |= seen;
            }
        }
    }
}
