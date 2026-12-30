//! Vehicles that fall asleep while they wait (change `m3-disable-while-paused`): the tries that
//! follow a start without effect (design D2), and the short charge at plug-in (D7).
//!
//! Owner: the [`Charger`](super::Charger), single task. Nothing here opens a gate or sends a frame:
//! a try is an ordinary pause, then an ordinary resume that asks the link for a switch-off. The link
//! alone judges, on a fresh reading, whether `$FD` may leave. Times are passed in.
use rapi::link::{is_fault_state, Start, SwitchOff};

use super::run_state::{is_active, STATE_DISABLED, STATE_NO_VEHICLE, STATE_SLEEPING};
use super::STATE_C;

const STATE_B: u8 = 0x02;
/// How long an offered charge may stay without effect (D3).
const WAIT_MS: u64 = 60_000;
/// The switch-off of each try.
const TRIES: [SwitchOff; 2] = [SwitchOff::TenSeconds, SwitchOff::ThirtySeconds];
/// The short charge: from the plug-in, in state C, and its current.
const SHORT_WINDOW_MS: u64 = 180_000;
const SHORT_CHARGE_MS: u64 = 30_000;
pub(super) const SHORT_CURRENT_A: u8 = 8;
pub(super) const SHORT_CURRENT_MA: u32 = SHORT_CURRENT_A as u32 * 1000;

/// The options of the installer on the page Vehicle, all off by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WakeOptions {
    pub wake_vehicle: bool,
    pub short_charge: bool,
    /// In mode Normal a car charges only once somebody started it (`m5-manual-start`).
    pub manual_start: bool,
}

/// What [`ChargerState`](super::ChargerState) tells of the wake (D8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VehicleWake {
    /// A try runs, from its `$FS` to the first active state after its `$FE`.
    Waking,
    /// The vehicle asked for nothing after the last try.
    NoAnswer,
    /// The short charge at plug-in runs or is about to start.
    Short,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    /// Nothing to watch.
    #[default]
    Idle,
    /// Nova started a charge with a vehicle there: since when only state B was read.
    Watching(Option<u64>),
    /// A try begins: the target is a pause until the controller is read asleep after its `$FS`, so a
    /// lost one is sent again.
    Pausing { sent: bool },
    /// Asleep for a try: the next start carries the switch-off, even hours later.
    Asleep,
    /// The `$FD` of the try was sent.
    Switching,
    /// The `$FE` of the try was sent.
    Starting { accepted: bool },
    /// All tries used, in vain.
    NoAnswer,
    /// State C, outside a short charge.
    Charging,
    /// The vehicle ended that charge itself: it is most likely full, and gets no try.
    Finished,
    /// The option was turned off during a switch-off: a pause until the controller sleeps.
    Cancelling,
}

/// The tries for the vehicle plugged in.
#[derive(Debug, Default)]
pub(super) struct Wake {
    phase: Phase,
    /// Tries since the vehicle last charged, or since the user last asked for a charge.
    used: usize,
    /// A vehicle was there when the latest `$FE` was sent.
    vehicle: bool,
    enabled: bool,
}

impl Wake {
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled && !enabled {
            self.phase = match self.phase {
                Phase::Switching => Phase::Cancelling,
                Phase::Charging | Phase::Finished => self.phase,
                _ => Phase::Idle,
            };
        }
        self.enabled = enabled;
    }

    /// The unplug is confirmed.
    pub fn unplugged(&mut self) {
        self.phase = Phase::Idle;
        self.used = 0;
    }

    /// The user ended a stop, or asked for a charge in another way: the tries are there again.
    pub fn user_resume(&mut self) {
        self.used = 0;
    }

    /// Nothing is watched until the next `$FE`: a gate, a pause, a fault or a lost link. A try whose
    /// `$FD` was not sent stays.
    pub fn stopped(&mut self) {
        if matches!(
            self.phase,
            Phase::Watching(_) | Phase::NoAnswer | Phase::Starting { .. } | Phase::Charging
        ) {
            self.phase = Phase::Idle;
        }
    }

    /// The controller restarted, or someone else disabled it.
    pub fn rebooted(&mut self) {
        if self.phase != Phase::Finished {
            self.phase = Phase::Idle;
        }
    }

    /// Nova's `$FS` was taken, whatever its reason.
    pub fn sleep_sent(&mut self) {
        self.phase = match self.phase {
            Phase::Pausing { .. } => Phase::Pausing { sent: true },
            Phase::Asleep | Phase::Finished | Phase::Cancelling => self.phase,
            _ => Phase::Idle,
        };
    }

    /// The `$FD` of a try was taken: the try is used.
    pub fn disable_sent(&mut self) {
        self.used += 1;
        self.phase = Phase::Switching;
    }

    /// It was not written after all.
    pub fn disable_cancelled(&mut self) {
        self.used = self.used.saturating_sub(1);
        self.phase = Phase::Asleep;
    }

    /// Nova's `$FE` was taken. `vehicle`: one was there at the last reading.
    pub fn enable_sent(&mut self, vehicle: bool) {
        match self.phase {
            Phase::Asleep => {
                // The link found no way to switch off, e.g. without the vehicle flag. The try is
                // used all the same: such a vehicle must not be paused all night.
                self.used += 1;
                self.vehicle = vehicle;
                self.phase = Phase::Starting { accepted: false };
            }
            Phase::Switching => {
                // Its `$FD` left only with a vehicle there. The pilot was not read since.
                self.vehicle = true;
                self.phase = Phase::Starting { accepted: false };
            }
            // Sent again: still the vehicle of the first one.
            Phase::Starting { .. } => {}
            _ => self.vehicle = vehicle,
        }
    }

    /// The final answer to that `$FE`.
    pub fn enable_answered(&mut self, accepted: bool) {
        let watch = self.enabled && accepted && self.vehicle;
        self.phase = match self.phase {
            Phase::Finished => Phase::Finished,
            Phase::Starting { .. } if watch => Phase::Starting { accepted: true },
            Phase::Starting { .. } => Phase::Idle,
            _ if watch => Phase::Watching(None),
            phase => phase,
        };
    }

    /// A new state reading, in wire order, but not the 0xFF of a try. `short`: during a short charge.
    /// One reading of state A says little: a vehicle that is there can show it on the way of a start.
    pub fn read(&mut self, state: u8, now_ms: u64, short: bool) {
        if state == STATE_C {
            self.used = 0;
            self.phase = match self.phase {
                // Should the charge go on into its slot, the wait starts there.
                Phase::Watching(_) if short => Phase::Watching(None),
                _ if short => Phase::Idle,
                _ => Phase::Charging,
            };
            return;
        }
        if state == STATE_DISABLED {
            self.rebooted();
        } else if is_fault_state(state) {
            self.stopped();
        }
        self.phase = match (self.phase, state) {
            (Phase::Charging, STATE_B) => Phase::Finished,
            (Phase::Charging | Phase::Cancelling, STATE_SLEEPING) => Phase::Idle,
            (Phase::Starting { accepted: true } | Phase::Watching(None), STATE_B) => {
                Phase::Watching(Some(now_ms))
            }
            (Phase::Starting { accepted: true }, STATE_NO_VEHICLE) => Phase::Watching(None),
            (Phase::Watching(Some(_)), s) if s != STATE_B => Phase::Watching(None),
            (Phase::Pausing { sent: true }, STATE_SLEEPING) => Phase::Asleep,
            (Phase::Pausing { .. }, STATE_NO_VEHICLE) => Phase::Idle,
            // The controller woke otherwise.
            (Phase::Asleep | Phase::Switching | Phase::Starting { .. } | Phase::Cancelling, s)
                if is_active(s) =>
            {
                Phase::Idle
            }
            (phase, _) => phase,
        };
    }

    /// The charge goes on after its short charge, into a slot or with the sun: watched from here.
    pub fn short_ended(&mut self, now_ms: u64) {
        if let Phase::Watching(Some(since_ms)) = &mut self.phase {
            *since_ms = now_ms;
        }
    }

    /// Once per evaluation. `allowed`: nothing but the wake holds the charge.
    pub fn evaluate(&mut self, now_ms: u64, allowed: bool, short: bool) {
        if !allowed {
            self.stopped();
            return;
        }
        let Phase::Watching(Some(since_ms)) = self.phase else {
            return;
        };
        if !short && now_ms.saturating_sub(since_ms) >= WAIT_MS {
            self.phase = if self.used < TRIES.len() {
                Phase::Pausing { sent: false }
            } else {
                Phase::NoAnswer
            };
        }
    }

    /// The target is a pause for the wake alone.
    pub fn pausing(&self) -> bool {
        matches!(self.phase, Phase::Pausing { .. } | Phase::Cancelling)
    }

    /// From the `$FD` of a try to its `$FE`.
    pub fn switching(&self) -> bool {
        self.phase == Phase::Switching
    }

    /// `start`, with the switch-off of the try if one waits for it.
    pub fn start(&self, start: Start) -> Start {
        match TRIES.get(self.used) {
            Some(&off) if start == Start::Wake && self.phase == Phase::Asleep => {
                Start::WakeAfter(off)
            }
            _ => start,
        }
    }

    /// What to show, `allowed` as in [`Wake::evaluate`].
    pub fn status(&self, allowed: bool) -> Option<VehicleWake> {
        match self.phase {
            _ if !allowed || !self.enabled => None,
            Phase::Pausing { sent: true }
            | Phase::Asleep
            | Phase::Switching
            | Phase::Starting { .. } => Some(VehicleWake::Waking),
            Phase::NoAnswer => Some(VehicleWake::NoAnswer),
            _ => None,
        }
    }
}

/// The short charge, once per counted plug-in: 30 s in state C, within 180 s that nothing stops.
#[derive(Debug, Default)]
pub(super) struct ShortCharge {
    pub enabled: bool,
    /// A plug-in that no evaluation has judged yet, or only during a pause from before it.
    pub plugged_ms: Option<u64>,
    since_ms: Option<u64>,
    charging_since_ms: Option<u64>,
    charged_ms: u64,
}

impl ShortCharge {
    /// The plug-in to judge now, unless its 180 s are over.
    pub fn take_plug_in(&mut self, now_ms: u64) -> Option<u64> {
        let recent = |plugged_ms: &u64| now_ms.saturating_sub(*plugged_ms) < SHORT_WINDOW_MS;
        self.plugged_ms.take().filter(recent)
    }

    pub fn begin(&mut self, plugged_ms: u64) {
        self.since_ms = Some(plugged_ms);
    }

    pub fn end(&mut self) {
        *self = Self {
            enabled: self.enabled,
            ..Self::default()
        };
    }

    pub fn active(&self) -> bool {
        self.since_ms.is_some()
    }

    /// Once per evaluation. `charging`: a fresh reading shows state C.
    pub fn follow(&mut self, now_ms: u64, charging: bool) {
        let Some(since_ms) = self.since_ms else {
            return;
        };
        if let Some(from_ms) = self.charging_since_ms {
            self.charged_ms += now_ms.saturating_sub(from_ms);
        }
        self.charging_since_ms = charging.then_some(now_ms);
        if now_ms.saturating_sub(since_ms) >= SHORT_WINDOW_MS || self.charged_ms >= SHORT_CHARGE_MS
        {
            self.end();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASLEEP: u8 = STATE_SLEEPING;

    /// Nova started a charge, and the vehicle shows in state B at 0 ms.
    fn offered() -> Wake {
        let mut w = Wake::default();
        w.set_enabled(true);
        w.enable_sent(true);
        w.enable_answered(true);
        w.read(STATE_B, 0, false);
        w
    }

    /// The pause of the try, seen asleep.
    fn paused(now_ms: u64) -> Wake {
        let mut w = offered();
        w.evaluate(now_ms, true, false);
        w.sleep_sent();
        w.read(ASLEEP, now_ms, false);
        assert_eq!(w.phase, Phase::Asleep);
        w
    }

    fn switching() -> Wake {
        let mut w = paused(WAIT_MS);
        w.disable_sent();
        w
    }

    /// The two tries of a vehicle that never starts.
    fn given_up() -> Wake {
        let mut w = offered();
        let mut now_ms = 0;
        for off in TRIES {
            now_ms += WAIT_MS;
            w.evaluate(now_ms, true, false);
            assert!(w.pausing());
            w.sleep_sent();
            w.read(ASLEEP, now_ms, false);
            assert_eq!(w.start(Start::Wake), Start::WakeAfter(off));
            w.disable_sent();
            w.enable_sent(false);
            w.enable_answered(true);
            w.read(STATE_B, now_ms, false);
        }
        w.evaluate(now_ms + WAIT_MS, true, false);
        assert_eq!(w.status(true), Some(VehicleWake::NoAnswer));
        w
    }

    #[test]
    fn a_try_begins_after_60_s_in_state_b() {
        let mut w = offered();
        w.evaluate(WAIT_MS - 1, true, false);
        assert!(!w.pausing());
        w.evaluate(WAIT_MS, true, false);
        assert!(w.pausing());
        // Its pause lasts until the controller is read asleep after a `$FS`.
        w.read(ASLEEP, WAIT_MS, false);
        assert!(w.pausing());
        w.sleep_sent();
        w.read(STATE_B, WAIT_MS, false);
        assert!(w.pausing());
        w.read(ASLEEP, WAIT_MS, false);
        assert!(!w.pausing());
    }

    #[test]
    fn only_an_accepted_start_with_a_vehicle_is_watched() {
        for (enabled, vehicle, accepted) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            let mut w = Wake::default();
            w.set_enabled(enabled);
            w.enable_sent(vehicle);
            w.enable_answered(accepted);
            w.read(STATE_B, 0, false);
            w.evaluate(WAIT_MS, true, false);
            assert_eq!(w.phase, Phase::Idle);
        }
    }

    #[test]
    fn another_state_or_a_closed_gate_ends_the_60_s() {
        let mut w = offered();
        w.read(STATE_NO_VEHICLE, 30_000, false);
        w.read(STATE_B, 31_000, false);
        w.evaluate(WAIT_MS + 30_999, true, false);
        assert!(!w.pausing());
        w.evaluate(WAIT_MS + 31_000, true, false);
        assert!(w.pausing());
        let ends: [fn(&mut Wake); 4] = [
            |w| w.evaluate(30_000, false, false),
            |w| w.read(0x06, 30_000, false),
            Wake::stopped,
            Wake::rebooted,
        ];
        for end in ends {
            let mut w = offered();
            end(&mut w);
            w.read(STATE_B, 31_000, false);
            w.evaluate(10 * WAIT_MS, true, false);
            assert_eq!(w.phase, Phase::Idle);
        }
    }

    #[test]
    fn a_switch_off_not_sent_waits_behind_a_gate_and_ends_with_an_active_reading() {
        let mut w = paused(WAIT_MS);
        w.evaluate(WAIT_MS, false, false);
        w.stopped();
        w.sleep_sent();
        assert_eq!(w.status(false), None);
        assert_eq!(w.start(Start::Hold), Start::Hold);
        assert_eq!(w.start(Start::Wake), Start::WakeAfter(TRIES[0]));
        w.read(STATE_B, WAIT_MS, false);
        assert_eq!(w.start(Start::Wake), Start::Wake);
    }

    #[test]
    fn a_try_without_switch_off_is_used_too() {
        let mut w = paused(WAIT_MS);
        w.enable_sent(true);
        assert_eq!(w.used, 1);
        // The same start sent again.
        w.enable_sent(false);
        assert_eq!((w.used, w.vehicle), (1, true));
    }

    #[test]
    fn a_switch_off_not_written_is_not_used() {
        let mut w = switching();
        w.disable_cancelled();
        assert_eq!(w.used, 0);
        assert_eq!(w.start(Start::Wake), Start::WakeAfter(TRIES[0]));
    }

    #[test]
    fn waking_ends_with_the_first_active_reading() {
        for state in [STATE_NO_VEHICLE, STATE_B, STATE_C] {
            // The answer to the `$FE` arrives, or is lost.
            for answered in [true, false] {
                let mut w = switching();
                w.enable_sent(false);
                assert_eq!(w.status(true), Some(VehicleWake::Waking));
                if answered {
                    w.enable_answered(true);
                }
                w.read(state, WAIT_MS, false);
                assert_eq!(w.status(true), None, "{state:#04x}, {answered}");
            }
        }
    }

    #[test]
    fn two_tries_until_the_vehicle_charges_leaves_or_the_user_asks() {
        let mut w = given_up();
        // Clouds.
        for _ in 0..5 {
            w.evaluate(0, false, false);
            w.sleep_sent();
            w.read(ASLEEP, 0, false);
            assert_eq!(w.start(Start::Wake), Start::Wake);
            w.enable_sent(true);
            w.enable_answered(true);
            w.read(STATE_B, 0, false);
            w.evaluate(WAIT_MS, true, false);
            assert_eq!(w.phase, Phase::NoAnswer);
        }
        let again: [fn(&mut Wake); 3] = [
            |w| w.read(STATE_C, 0, false),
            Wake::unplugged,
            Wake::user_resume,
        ];
        for ends in again {
            let mut w = given_up();
            ends(&mut w);
            assert_eq!(w.used, 0);
        }
        // Not paused, the user changes nothing for the vehicle: the sentence stays.
        w.user_resume();
        assert_eq!(w.status(true), Some(VehicleWake::NoAnswer));
    }

    #[test]
    fn a_vehicle_that_ended_its_charge_gets_no_try() {
        let mut w = offered();
        w.read(STATE_C, 1_000, false);
        // Turned off and on again meanwhile.
        w.set_enabled(false);
        w.set_enabled(true);
        w.read(STATE_B, 2_000, false);
        w.sleep_sent();
        w.enable_sent(true);
        w.enable_answered(true);
        w.read(STATE_B, 3_000, false);
        w.evaluate(10 * WAIT_MS, true, false);
        assert_eq!(w.phase, Phase::Finished);
        w.unplugged();
        assert_eq!(w.phase, Phase::Idle);
    }

    #[test]
    fn a_charge_paused_by_nova_or_short_is_not_finished() {
        let mut paused = offered();
        paused.read(STATE_C, 1_000, false);
        paused.sleep_sent();
        paused.read(STATE_B, 2_000, false);
        let mut short = offered();
        short.read(STATE_C, 1_000, true);
        short.read(STATE_B, 2_000, true);
        let mut fault = offered();
        fault.read(STATE_C, 1_000, false);
        fault.read(0x06, 2_000, false);
        fault.read(STATE_B, 3_000, false);
        for w in [paused, fault] {
            assert_eq!(w.phase, Phase::Idle);
        }
        // The 60 s start with the slot that takes over.
        short.evaluate(3 * WAIT_MS, true, true);
        assert!(!short.pausing());
        short.short_ended(3 * WAIT_MS);
        short.evaluate(4 * WAIT_MS - 1, true, false);
        assert!(!short.pausing());
        short.evaluate(4 * WAIT_MS, true, false);
        assert!(short.pausing());
    }

    #[test]
    fn a_short_charge_gets_no_try_before_it_goes_on() {
        let mut w = offered();
        w.evaluate(3 * WAIT_MS, true, true);
        assert!(!w.pausing());
        w.short_ended(3 * WAIT_MS);
        w.evaluate(4 * WAIT_MS - 1, true, false);
        assert!(!w.pausing());
        w.evaluate(4 * WAIT_MS, true, false);
        assert!(w.pausing());
    }

    #[test]
    fn the_option_turned_off_ends_the_try() {
        let mut w = paused(WAIT_MS);
        w.set_enabled(false);
        assert_eq!(w.start(Start::Wake), Start::Wake);
        // During the switch-off a pause puts the controller to sleep first.
        for state in [ASLEEP, STATE_B] {
            let mut w = switching();
            w.set_enabled(false);
            assert!(w.pausing() && !w.switching());
            w.sleep_sent();
            w.read(state, WAIT_MS, false);
            assert!(!w.pausing());
        }
    }

    #[test]
    fn the_short_charge_ends_after_30_s_in_state_c_or_180_s() {
        let mut s = ShortCharge::default();
        s.begin(0);
        for now_ms in (0..=10_000).step_by(1_000) {
            s.follow(now_ms, true);
        }
        s.follow(11_000, false);
        s.follow(100_000, true);
        s.follow(118_999, true);
        assert!(s.active());
        s.follow(119_000, true);
        assert!(!s.active());
        s.begin(0);
        s.follow(SHORT_WINDOW_MS - 1, false);
        assert!(s.active());
        s.follow(SHORT_WINDOW_MS, false);
        assert!(!s.active());
    }
}
