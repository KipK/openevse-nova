//! Fake controller and virtual-clock harness for the link tests.
//!
//! The fake answers in the real controller formats (seq echo, `^XK` checksum, CR only)
//! and models what the link scenarios need: heartbeat supervision with its timer and
//! fallback, boot lock on/off, the volatile voltage reset at boot, the PP cable clamp,
//! `$FF` flag writes, `$NK` for commands not compiled in, and one-shot reply overrides. It is
//! not a protocol oracle: golden frames remain the reference for formats.
//!
//! Change `m1-charge-control` (task 2.3) adds, all opt-in so earlier scenarios keep their
//! exchanges: the real `$AT` order (after the reply, v9 `processCmd` l.943–952), a trailing
//! `$AT` that reaches Nova after its next command, `$AT` before the reply in a separate rx
//! chunk, the real boot order (`$AT 00`, `$AT FE` under the delay timer, `$AB`), autonomous
//! sleep and wake, the front button ([`FrontButton`]: local toggle, or `$AN 0`/`$AN 1` when
//! disabled by flag 0x8000), fault entry and recovery, and a ground-truth record of who caused
//! each change into or out of sleeping.
//!
//! The harness checks the spec "Link output invariants" on every emitted frame (see
//! [`Harness::check_invariants`]). The `evse-core` end-to-end tests include this module by
//! `#[path]` and drive the link with the constraint resolver through [`CoreFn`].
#![allow(dead_code)]

pub mod display;
mod pause_release;
pub mod voltage;

use rapi::link::{
    ConsoleLimits, ConsoleOutcome, ConsoleRequest, Health, InstallerOutcome, Link, LinkConfig,
    LinkEvent, Rejected, RequestId, Start, SwitchOff, Target, TargetKind, CONSOLE_SEND_WINDOW_MS,
    INSTALLER_SEND_WINDOW_MS, MAX_VOLTAGE_MV, MIN_VOLTAGE_MV,
};
use rapi::{checksum, decode, Event, Frame, Inbound, LineReader, ReplyKind};
use rapi::{ConsoleCommand, DisplayType, Feature, InstallerCommand, InstallerGrant, ServiceLevel};
// For the unit tests of `rapi`, a `no_std` crate.
use std::{
    boxed::Box,
    string::{String, ToString},
    vec::Vec,
};

use display::{changing_screen, is_fault, DisplayWatch, FakeDisplay};
use pause_release::PauseRelease;

/// `$FF` letter → (`$GE` bit, bit set means disabled, safety check), from the ECF defines
/// of the controller headers (see `rapi::link::variant`). Independent copy for the fake
/// and the invariant checker.
pub fn ff_letter(letter: &str) -> Option<(u16, bool, bool)> {
    Some(match letter {
        "B" => (0x8000, true, false),
        "D" => (0x0002, true, true),
        "V" => (0x0004, true, true),
        "G" => (0x0008, true, true),
        "R" => (0x0010, true, true),
        "F" => (0x0200, true, true),
        "T" => (0x0400, true, true),
        "P" => (0x0040, false, true),
        "Z" => (0x0800, true, true),
        "L" => (0x2000, true, true),
        // 0x4000, or the flag of T on a build that shares it (see `shared_over_current`).
        "O" => (0x4400, true, true),
        _ => return None,
    })
}

/// `$AB` postcodes meaning POST failed (v9 `main.cpp`; 0x11 on SAMD). Independent copy.
pub const POST_FAILURE_CODES: [u8; 4] = [0x07, 0x08, 0x09, 0x11];

/// Who changed the controller state (ground truth for the oracles).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// A RAPI command from Nova (`$FS`, `$FD`, `$FE`, `$SB`).
    Nova,
    /// The front button, acted on locally (button enabled).
    Button,
    /// The delay timer (sleep at boot or at its start time).
    DelayTimer,
    /// The controller on its own: other autonomous sleep or wake, fault entry or recovery.
    Own,
    /// A power cycle.
    Boot,
    /// A debug-console command (change `m1-debug-console`).
    Console,
}

/// What the controller does with `$FF B` and with a press (change `m3-restart-without-button`,
/// D6): both are compiled by `BTN_MENU` (v9 `rapi_proc.cpp`, `main.cpp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontButton {
    /// `$FF B 0` disables it: presses then arrive as `$AN`.
    Obeys,
    /// Built without `BTN_MENU`: `$FF B` is answered `$NK`, and a press does nothing.
    Absent,
    /// `$FF B` answers `$OK` but bit 0x8000 never changes (a misread or odd build): presses act
    /// locally.
    Kept,
    /// Older than `$FF B` (before 6.1.x): `$NK`, and presses act locally. Goes with an old
    /// [`FakeController::version`].
    Old,
}

impl FrontButton {
    pub const ALL: [FrontButton; 4] = [Self::Obeys, Self::Absent, Self::Kept, Self::Old];
}

/// One state change of the fake controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transition {
    pub at_ms: u64,
    pub from: u8,
    pub to: u8,
    pub cause: Cause,
}

/// One-shot reply override for the next command with a given name.
#[derive(Clone, Debug)]
pub enum Override {
    /// No reply at all.
    Mute,
    /// `$NK^XX`: the controller could not read the command.
    BareNak,
    /// `$OK <data> :SS`.
    Ok(&'static str),
    /// `$NK <data> :SS`.
    Nk(&'static str),
    /// The command is executed but its reply is lost.
    ReplyLost,
    /// The command is executed and its reply arrives with a broken checksum (unusable).
    Corrupt,
}

/// Something that happens to the controller right before it receives the next link frame
/// named in [`Harness::before_frame`] (change `m2-grid-voltage`, task 1.6: a reboot at any
/// frame boundary, also just before a `$SV`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameHook {
    /// Power cycle whose `$AB` is lost.
    SilentReboot,
    /// Power cycle whose `$AB` reaches Nova before the frame's answer.
    NotifiedReboot,
    /// [`FakeController::change_service_level`].
    ServiceLevel,
    /// [`FakeController::power_on`]: the frame is buffered until [`FakeController::finish_boot`].
    PowerOn,
}

#[derive(Clone, Debug)]
pub struct FakeController {
    pub version: &'static str,
    pub heartbeat_supported: bool,
    pub hb_interval_s: u16,
    pub hb_fallback_a: u8,
    pub hb_trigger: u16,
    pub hb_last_pulse_ms: u64,
    /// Voltmeter build: `$SV` is not compiled in and `$GG` reports a measured voltage.
    pub voltmeter: bool,
    pub boot_lock_enabled: bool,
    pub boot_locked: bool,
    pub eeprom_max_a: u8,
    /// PP cable rating; clamps the maximum in states B/C when PP is active.
    pub pp_cable_a: Option<u8>,
    pub capacity_a: u8,
    pub voltage_mv: u32,
    /// The build default `m_Voltage` takes at boot and on a service-level change
    /// (`MV_FOR_L2` 240000 mV, or 120000 / 230000 mV, or a value unknown to Nova).
    pub default_voltage_mv: u32,
    /// Ground truth: `voltage_mv` was set by a `$SV` (not reset to the default since).
    pub voltage_from_nova: bool,
    /// Ground truth for the last `$GG` answered: `voltage_from_nova` at that moment.
    pub last_gg_from_nova: Option<bool>,
    /// A controller that keeps only whole volts of a `$SV` (design A19, unverified on v8).
    pub sv_whole_volts: bool,
    pub state: u8,
    pub elapsed_s: u32,
    pub ge_flags: u16,
    /// A 9.0.0 of before 2026-07-10: `$FF O` acts on the flag of `$FF T`.
    pub shared_over_current: bool,
    /// `$GF`: GFI trips, missing grounds, stuck relays.
    pub fault_counts: [u32; 3],
    /// `$GP`: DS3231, MCP9808, TMP007, in 0.1 °C (-2560: absent).
    pub temperatures_dc: [i16; 3],
    /// Command names answered `$NK :SS` (not compiled in).
    pub absent: Vec<&'static str>,
    /// Ground truth: `$NK` with a sequence id given to a `$GV`, `$GE`, `$GC` or `$GS`, all of which
    /// this controller has. A test that makes such a line up counts it too.
    pub refused_reads: u32,
    /// Drop every frame without reply (cut line).
    pub mute: bool,
    overrides: Vec<(&'static str, Override)>,
    /// Every frame body received (without seq), with its time.
    pub log: Vec<(u64, String)>,
    /// J1772 state when awake (the pilot reading): 0x01, 0x02 or 0x03.
    pub awake_state: u8,
    /// After each command, send `$AT` if state, pilot, capacity or vflags changed since the
    /// last one, after the reply (`RapiSendEvseState` is a no-op inside `processCmd`).
    pub at_events: bool,
    /// The trailing `$AT` of a command reaches Nova after its next command was sent: it is
    /// delivered first in the next answer, as a separate chunk.
    pub late_at: bool,
    /// Robustness case (not the controller's order): the trailing `$AT` comes before the
    /// reply, in a separate chunk.
    pub at_before_reply: bool,
    pub button: FrontButton,
    /// Number of `$FF` frames the controller received (EEPROM write proxy).
    pub ff_received: u32,
    /// Go silent (`mute`) right after receiving an `$FF B`, before its verifying `$GE`.
    pub mute_after_ff_b: bool,
    /// Last `$AT` content sent: (state, pilot, capacity, vflags).
    at_sent: Option<(u8, u8, u8, u16)>,
    deferred_at: Vec<u8>,
    /// Ground truth: every state change made through the methods of this fake.
    pub transitions: Vec<Transition>,
    /// Ground truth: times of the presses that changed the state and put nothing of that
    /// change on the wire (boot-locked `Enable()`, or `Sleep()` whose `$AT` was suppressed).
    pub silent_presses: Vec<u64>,
    /// Between [`FakeController::power_on`] and [`FakeController::finish_boot`]: the
    /// controller's serial port is open (v9 `main.cpp` l.2487) but it reads nothing, first
    /// for about 1.5 s before `Init()` (`OnboardDisplay::Init`), then during its POST.
    in_post: bool,
    /// Time of the last [`FakeController::power_on`].
    power_on_at_ms: u64,
    /// Power cycles so far, also those that change no state.
    pub boots: u32,
    /// The `$AT 00` of this boot was sent ([`FakeController::boot_report`]).
    reported: bool,
    /// Frames received during the POST, in order: the boot-lock loop (or `loop()`) runs
    /// them after `$AB` (v9 `main.cpp` l.2507).
    post_rx: Vec<(Vec<u8>, bool)>,
    /// The frame being answered came from the debug console (set by the harness): state
    /// changes it causes are recorded as [`Cause::Console`].
    pub from_console: bool,
    /// Times of the `$FR` frames run: the controller answers nothing and reboots; the test
    /// delivers the boot (`boot`/`reboot`) when it wants.
    pub restarts_requested: Vec<u64>,
    /// An `Enable()` left the controller in 0x00 (unknown): `Update()` moves it to the
    /// awake state once that pilot reading has lasted `DELAY_STATE_TRANSITION` (250 ms), or
    /// `DELAY_STATE_TRANSITION_A` (25 ms) when it is A, no vehicle (v9 `open_evse.h`
    /// l.548-551, `J1772EvseController.cpp` l.711-727, l.1797), with the cause of the
    /// `$FE`. Applied by [`FakeController::tick`].
    waking: Option<(u64, Cause)>,
    /// The tick that ended a `waking` changed the state: its `$AT` is due
    /// ([`FakeController::take_wake_at`]).
    woke: bool,
    /// Drop the next trailing `$AT` (failure injection: a line lost on the wire).
    pub drop_next_at: bool,
    /// `Enable()` reaches the awake state on the first `Update()` after it: while asleep
    /// `Update()` returns early, so the transition filter keeps its pre-pause state and
    /// start time, and a pilot equal to them passes the l.1797 time test at once. The
    /// `$AT` of the wake then trails the `$FE` reply (same chunk). The 25 / 250 ms delay
    /// is not a lower bound (safety re-pass of the L3 fix).
    pub immediate_wake: bool,
    /// What `$GG` tells instead of the capacity while charging, mA (change
    /// `m2-load-shedding`): a vehicle of its own, negative = no value in any state.
    pub gg_ma: Option<i32>,
    /// The last current measured in state C. The controller measures only there and
    /// `chargingOff()` zeroes it (`J1772EvseController.cpp` l.520, l.2040): it stays after a
    /// `Sleep()` until the relay opens, 3 s later at most (l.1502).
    gg_measured_ma: i32,
    /// `Sleep()` from state C leaves the relay closed until the vehicle stops drawing, 3 s at
    /// most (`J1772EvseController.cpp` l.748, l.1486-1512), so the `$AT fe` it sends still
    /// carries vflag 0x0040. How long; 0: the first `Update()` after the `$AT` opens it.
    pub sleep_relay_ms: u64,
    /// When the relay left closed by a `Sleep()` opens.
    relay_opens_at: Option<u64>,
    /// The delay timer is on, valid, and outside its window: it puts the controller back to
    /// sleep 1 s after any wake that no one made at the button (`main.cpp` l.2330-2372). A
    /// wake by the controller itself is the start of that window: it ends this.
    pub delay_timer_valid: bool,
    /// The delay timer is on and inside its window: `CheckTime()` wakes the controller 1 s after any
    /// sleep that no one made at the button, again and again, but not under the boot lock, whose
    /// loop never calls it. A cold boot starts awake in 0x00: `Init()` runs before the timer is read
    /// (8.2.3 `main.cpp` l.2434-2437, l.2337-2352).
    pub delay_timer_window: bool,
    /// Vflag 0x0100 (EV connected) follows the vehicle of `awake_state`, asleep too, but not under
    /// the boot lock, where the controller never reads its pilot (change `m2-session-limits`,
    /// A12, A13). Off: never set, so that a sleep reads as "no vehicle".
    pub ev_flag: bool,
    /// No pilot reads while disabled (vehicle-wake F5).
    frozen_pilot: u8,
    frozen_connected: bool,
    /// Vflags set whatever the state (change `m3-controller-installer-tools`): 0x0002, 0x0040,
    /// 0x0080 or 0x0100, which this fake does not derive from what happened.
    pub extra_vflags: u16,
    /// `$SC <n> M`: 80 until it is written, once.
    pub hw_max_a: u8,
    /// The maximum kept for the service level not in force: `$SL` swaps it with `eeprom_max_a`.
    pub other_level_max_a: u8,
    /// `$SA`/`$GA`: scale and offset, 16 bits each.
    pub calibration: [i16; 2],
    /// Over its temperature threshold: no `$SC` raises the current.
    pub too_hot: bool,
    /// What its display shows.
    pub display: FakeDisplay,
}

impl FakeController {
    /// v9 controller already running and charging at 32 A, heartbeat configured 30 s / 6 A
    /// and pulsed at t = 0, boot lock enabled and already released, `$SV 230000` applied
    /// by a previous Nova run.
    pub fn charging_v9() -> FakeController {
        FakeController {
            version: "9.0.0.core",
            heartbeat_supported: true,
            hb_interval_s: 30,
            hb_fallback_a: 6,
            hb_trigger: 0,
            hb_last_pulse_ms: 0,
            voltmeter: false,
            boot_lock_enabled: true,
            boot_locked: false,
            eeprom_max_a: 32,
            pp_cable_a: None,
            capacity_a: 32,
            voltage_mv: 230_000,
            default_voltage_mv: 240_000,
            voltage_from_nova: true,
            last_gg_from_nova: None,
            sv_whole_volts: false,
            state: 0x03,
            elapsed_s: 100,
            ge_flags: 0,
            shared_over_current: false,
            fault_counts: [0; 3],
            temperatures_dc: [250, -2560, -2560],
            absent: Vec::new(),
            refused_reads: 0,
            mute: false,
            overrides: Vec::new(),
            log: Vec::new(),
            awake_state: 0x03,
            at_events: false,
            late_at: false,
            at_before_reply: false,
            button: FrontButton::Obeys,
            ff_received: 0,
            mute_after_ff_b: false,
            at_sent: None,
            deferred_at: Vec::new(),
            transitions: Vec::new(),
            silent_presses: Vec::new(),
            in_post: false,
            power_on_at_ms: 0,
            boots: 0,
            reported: false,
            post_rx: Vec::new(),
            from_console: false,
            restarts_requested: Vec::new(),
            waking: None,
            woke: false,
            drop_next_at: false,
            immediate_wake: false,
            gg_ma: None,
            gg_measured_ma: 0,
            sleep_relay_ms: 0,
            relay_opens_at: None,
            delay_timer_valid: false,
            delay_timer_window: false,
            ev_flag: false,
            frozen_pilot: 0,
            frozen_connected: false,
            extra_vflags: 0,
            hw_max_a: 80,
            other_level_max_a: 24,
            calibration: [220, 0],
            too_hot: false,
            display: FakeDisplay::default(),
        }
    }

    pub fn idle_v9() -> FakeController {
        FakeController {
            state: 0x01,
            awake_state: 0x01,
            elapsed_s: 0,
            ..FakeController::charging_v9()
        }
    }

    /// Overrides not consumed yet.
    pub fn pending_overrides(&self) -> usize {
        self.overrides.len()
    }

    /// The next command named `name` gets `reply` instead of its normal answer.
    pub fn override_next(&mut self, name: &'static str, reply: Override) {
        self.overrides.push((name, reply));
    }

    /// An override for the next command named `name` is pending.
    pub fn has_override(&self, name: &str) -> bool {
        self.overrides.iter().any(|(n, _)| *n == name)
    }

    /// Drop every pending override: the controller answers normally from now on.
    pub fn clear_overrides(&mut self) {
        self.overrides.clear();
    }

    pub fn v8(&self) -> bool {
        self.version.starts_with("8.")
    }

    /// The bound of `$SC <n>`: 24 A at level 1, whatever was written.
    pub fn hardware_max_a(&self) -> u8 {
        let level_2 = self.ge_flags & 0x0001 != 0;
        self.hw_max_a.min(if level_2 { 80 } else { 24 })
    }

    /// `GetMaxCurrentCapacity()`: EEPROM maximum, PP-clamped in B/C (design D11).
    pub fn max_a(&self) -> u8 {
        let pp_active = if self.v8() {
            self.version.ends_with(".T2")
        } else {
            self.ge_flags & 0x0040 != 0
        };
        match self.pp_cable_a {
            Some(cable) if pp_active && matches!(self.state, 0x02 | 0x03) => {
                cable.min(self.eeprom_max_a)
            }
            _ => self.eeprom_max_a,
        }
    }

    /// The bound of `$SC <n> V`: from 9.4 on the hardware maximum and the cable, no longer the
    /// maximum in EEPROM (`SetCurrentCapacity`, `nosave == 2`, `origin/dev` cec56c5).
    fn volatile_max_a(&self) -> u8 {
        if !self.version.trim_start_matches('D').starts_with("9.4") {
            return self.max_a();
        }
        match self.pp_cable_a {
            Some(cable) if self.ge_flags & 0x0040 != 0 && matches!(self.state, 0x02 | 0x03) => {
                cable.min(self.hardware_max_a())
            }
            _ => self.hardware_max_a(),
        }
    }

    pub fn relay_closed(&self) -> bool {
        self.state == 0x03 || (self.state == 0xFE && self.relay_opens_at.is_some())
    }

    fn pilot(&self) -> u8 {
        if self.state == 0xFF {
            self.frozen_pilot
        } else {
            self.awake_state
        }
    }

    fn vflags(&self) -> u16 {
        let mut v = self.extra_vflags;
        if self.boot_locked {
            v |= 0x4000;
        }
        if self.relay_closed() {
            v |= 0x0040;
        }
        let connected = if self.state == 0xFF {
            self.frozen_connected
        } else {
            self.ev_flag && !self.boot_locked && matches!(self.awake_state, 0x02 | 0x03)
        };
        if connected {
            v |= 0x0100;
        }
        // Not in the `$AT 00` of `Init()`.
        if (self.delay_timer_valid || self.delay_timer_window) && !self.in_post {
            v |= 0x1000;
        }
        v
    }

    /// Names of the frames that a booting controller has in its serial port.
    pub fn buffered(&self) -> Vec<String> {
        let bodies = self.post_rx.iter().map(|(frame, _)| parse_frame(frame).0);
        bodies.collect()
    }

    /// When the reset of a controller still booting was.
    pub fn reset_at(&self) -> Option<u64> {
        self.in_post.then_some(self.power_on_at_ms)
    }

    /// When the delay timer wakes the controller (see [`FakeController::delay_timer_window`]).
    fn timer_wake_at(&self) -> Option<u64> {
        let last = self.transitions.last()?;
        (self.delay_timer_window
            && !self.boot_locked
            && self.state == 0xFE
            && last.cause != Cause::Button)
            .then(|| last.at_ms.saturating_add(1000))
    }

    /// When the pending `Enable()` reaches its awake state (see [`FakeController::tick`]).
    pub fn next_event_ms(&self) -> Option<u64> {
        self.waking
            .map(|(at_ms, _)| at_ms.saturating_add(self.wake_delay_ms()))
            .or(self.timer_sleep_at())
            .or(self.timer_wake_at())
    }

    /// When the valid delay timer ends the wake in force (see
    /// [`FakeController::delay_timer_valid`]).
    fn timer_sleep_at(&self) -> Option<u64> {
        let last = self.transitions.last()?;
        (self.delay_timer_valid
            && !self.boot_locked
            && matches!(self.state, 0x01..=0x03)
            && last.cause != Cause::Button)
            .then(|| last.at_ms.saturating_add(1000))
    }

    /// Nova is down: what the controller has sent, or was about to send late, is lost.
    pub fn lose_pending_reports(&mut self) {
        self.deferred_at.clear();
        self.woke = false;
    }

    /// How long `Update()` keeps 0x00 after an `Enable()`: the pilot reading must last
    /// `DELAY_STATE_TRANSITION_A` (25 ms) for A, `DELAY_STATE_TRANSITION` (250 ms) otherwise.
    fn wake_delay_ms(&self) -> u64 {
        if self.awake_state == 0x01 {
            25
        } else {
            250
        }
    }

    /// The `$AT` the controller sends when `Update()` leaves 0x00 after an `Enable()`
    /// (empty when none is due, when `$AT` events are off or the line is cut).
    pub fn take_wake_at(&mut self) -> Vec<u8> {
        if !core::mem::take(&mut self.woke) || !self.at_events {
            return Vec::new();
        }
        if self.mute {
            // Sent, and lost on the cut line: the controller does not know, and compares its
            // next `$AT` with this one (`RapiSendEvseState`, v9 `rapi_proc.cpp` l.1195-1222).
            let _lost = self.at_if_changed();
            return Vec::new();
        }
        match self.at_if_changed() {
            Some(at) if !core::mem::take(&mut self.drop_next_at) => {
                let mut bytes = core::mem::take(&mut self.deferred_at);
                bytes.extend(at);
                bytes
            }
            _ => Vec::new(),
        }
    }

    /// Heartbeat supervision timer, as `HsExpirationCheck()` (v9 `J1772EvseController.cpp`
    /// ~l.2407): on every expiry the current drops to the fallback, if lower, and the timer
    /// restarts, so a capacity raised after a fallback is lowered again one interval later.
    pub fn tick(&mut self, now_ms: u64) {
        if self.relay_opens_at.is_some_and(|at_ms| now_ms >= at_ms) {
            self.relay_opens_at = None;
        }
        if let Some((at_ms, cause)) = self.waking {
            if self.state != 0x00 {
                self.waking = None;
            } else if now_ms >= at_ms.saturating_add(self.wake_delay_ms()) {
                self.waking = None;
                self.woke = true;
                self.set_state(now_ms, self.awake_state, cause);
            }
        }
        if self.timer_sleep_at().is_some_and(|at_ms| now_ms >= at_ms) {
            self.set_state(now_ms, 0xFE, Cause::DelayTimer);
            self.woke = true;
        }
        if self.timer_wake_at().is_some_and(|at_ms| now_ms >= at_ms) {
            self.set_state(now_ms, 0x00, Cause::DelayTimer);
            self.waking = Some((now_ms, Cause::DelayTimer));
        }
        let interval_ms = u64::from(self.hb_interval_s) * 1000;
        // `Update()` returns before the check while asleep or disabled (l.1470, l.1484-1546).
        if self.heartbeat_supported
            && !matches!(self.state, 0xFE | 0xFF)
            && self.hb_interval_s > 0
            && now_ms > self.hb_last_pulse_ms.saturating_add(interval_ms)
        {
            self.hb_trigger = 2;
            self.capacity_a = self.capacity_a.min(self.hb_fallback_a);
            self.hb_last_pulse_ms = now_ms;
        }
    }

    /// Power cycle. Returns the `$AB` frame (callers may drop it to model a lost notice).
    pub fn reboot(&mut self, now_ms: u64, state_after: u8) -> Vec<u8> {
        self.reboot_with_postcode(now_ms, state_after, 0x00)
    }

    /// Power cycle whose POST reports `postcode`. A POST failure (07, 08, 09, 11) leaves
    /// the controller in that fault state, still serving RAPI (`UL_COMPLIANT` POST loop).
    pub fn reboot_with_postcode(&mut self, now_ms: u64, state_after: u8, postcode: u8) -> Vec<u8> {
        let state_after = if POST_FAILURE_CODES.contains(&postcode) {
            postcode
        } else {
            state_after
        };
        self.power_cycle(now_ms);
        self.set_state(now_ms, state_after, Cause::Boot);
        self.ab_line(postcode)
    }

    fn power_cycle(&mut self, now_ms: u64) {
        self.boots += 1;
        self.capacity_a = self.eeprom_max_a;
        self.voltage_mv = self.default_voltage_mv;
        self.voltage_from_nova = false;
        self.boot_locked = self.boot_lock_enabled;
        self.hb_trigger = 0;
        self.hb_last_pulse_ms = now_ms;
        self.elapsed_s = 0;
        self.display.by_controller = true;
        self.display.draw();
        self.deferred_at.clear();
        // A reset loses a pending `Enable()`: `Update()` would otherwise finish it into the
        // awake state, even under the boot lock (proptest seed "SB at 658000 within the
        // minimum off time from 657225").
        self.waking = None;
        self.woke = false;
        // A reset loses what an unfinished boot buffered.
        self.in_post = false;
        self.reported = false;
        self.post_rx.clear();
    }

    fn ab_line(&self, postcode: u8) -> Vec<u8> {
        let mut bytes = line(&format!("AB {postcode:02X} {}", self.version));
        // v9 prints a junk line after `$AB`.
        bytes.extend_from_slice(b"0\r\n");
        bytes
    }

    /// A service-level change without a reboot (the automatic L1/L2 switch, the LCD menu,
    /// `$SL`): `m_Voltage` back at the build default and the current at its maximum (design
    /// A14, v9 `J1772EvseController.cpp` l.770-791). Nothing is sent.
    pub fn change_service_level(&mut self) {
        self.voltage_mv = self.default_voltage_mv;
        self.voltage_from_nova = false;
        self.capacity_a = self.max_a();
    }

    /// Power cycle in the real boot order: `Init()` force-sends `$AT 00`, the delay timer
    /// (`asleep`) then sleeps with `$AT FE`, and `$AB` comes last (v9 `main.cpp` l.2427,
    /// l.2435; `J1772EvseController.cpp` l.1341, l.1384, l.1393). Awake, the controller stays
    /// in state 0x00 until `$SB` when the boot lock is enabled, else it reports its pilot
    /// state after `$AB`. Returns every byte in order (callers may drop some).
    pub fn boot(&mut self, now_ms: u64, asleep: bool) -> Vec<u8> {
        let mut bytes = self.begin_boot(now_ms);
        bytes.extend(self.finish_boot(now_ms, asleep));
        bytes
    }

    /// First half of [`FakeController::boot`]: [`FakeController::power_on`] then
    /// [`FakeController::boot_report`].
    pub fn begin_boot(&mut self, now_ms: u64) -> Vec<u8> {
        self.power_on(now_ms);
        self.boot_report()
    }

    /// Power cycle up to the opening of the serial port, before `Init()`: nothing is sent
    /// yet. Until [`FakeController::finish_boot`], frames are buffered unanswered, as the
    /// controller reads its serial port only after `$AB`.
    pub fn power_on(&mut self, now_ms: u64) {
        self.power_cycle(now_ms);
        self.set_state(now_ms, 0x00, Cause::Boot);
        self.in_post = true;
        self.power_on_at_ms = now_ms;
    }

    /// The `$AT 00` that `Init()` forces before its POST (once per boot; empty otherwise).
    pub fn boot_report(&mut self) -> Vec<u8> {
        if !self.in_post || self.reported {
            return Vec::new();
        }
        self.reported = true;
        self.at_line()
    }

    /// Between [`FakeController::power_on`] and [`FakeController::finish_boot`].
    pub fn in_post(&self) -> bool {
        self.in_post
    }

    /// Second half of [`FakeController::boot`]: the end of the POST (`$AT FE` under the
    /// delay timer, `$AB`, the pilot state when not boot-locked), then the frames buffered
    /// since [`FakeController::power_on`], run and answered in order. Sends the `$AT 00`
    /// first if [`FakeController::boot_report`] did not. Returns every byte in order.
    pub fn finish_boot(&mut self, now_ms: u64, asleep: bool) -> Vec<u8> {
        self.end_boot(now_ms, asleep, 0x00)
    }

    /// [`FakeController::finish_boot`] of a POST that fails: `$AB` reports the fault state in which
    /// the controller stays, and in which it runs what it buffered.
    pub fn fail_boot(&mut self, now_ms: u64, postcode: u8) -> Vec<u8> {
        self.end_boot(now_ms, false, postcode)
    }

    fn end_boot(&mut self, now_ms: u64, asleep: bool, postcode: u8) -> Vec<u8> {
        let mut bytes = self.boot_report();
        if asleep {
            self.set_state(now_ms, 0xFE, Cause::DelayTimer);
            bytes.extend(self.at_line());
        }
        bytes.extend(self.ab_line(postcode));
        if postcode != 0x00 {
            self.set_state(now_ms, postcode, Cause::Boot);
        } else if !asleep && !self.boot_locked {
            self.set_state(now_ms, self.awake_state, Cause::Boot);
            bytes.extend(self.at_line());
        }
        self.in_post = false;
        self.reported = false;
        for (frame, from_console) in core::mem::take(&mut self.post_rx) {
            self.from_console = from_console;
            bytes.extend(self.on_frame(now_ms, &frame));
            self.from_console = false;
        }
        bytes
    }

    fn set_state(&mut self, now_ms: u64, state: u8, cause: Cause) {
        if state != self.state {
            if state == 0xFF {
                self.frozen_pilot = self.awake_state;
                self.frozen_connected = self.vflags() & 0x0100 != 0;
            }
            self.transitions.push(Transition {
                at_ms: now_ms,
                from: self.state,
                to: state,
                cause,
            });
            self.relay_opens_at = (self.state == 0x03 && state == 0xFE)
                .then(|| now_ms.saturating_add(self.sleep_relay_ms));
        }
        self.state = state;
        if is_fault(state) {
            self.display.draw();
        }
    }

    /// What a new `$AT` is compared with. The relay flag alone sends none: it is not in
    /// `ECVF_CHANGED_TEST` (`J1772EvseController.h` l.125).
    fn at_content(&self) -> (u8, u8, u8, u16) {
        let vflags = self.vflags() & !0x0040;
        (self.state, self.pilot(), self.capacity_a, vflags)
    }

    /// `$AT` with the current state, recorded as sent.
    pub fn at_line(&mut self) -> Vec<u8> {
        let (state, pilot, amps, _) = self.at_content();
        let vflags = self.vflags();
        self.at_sent = Some(self.at_content());
        line(&format!("AT {state:02x} {pilot:02x} {amps} {vflags:04x}"))
    }

    /// The `$AT` of a change the controller makes by itself, after a deferred `$AT` of an
    /// earlier change (`late_at`): the wire keeps the order of the changes.
    fn spontaneous_at(&mut self) -> Vec<u8> {
        let mut bytes = core::mem::take(&mut self.deferred_at);
        bytes.extend(self.at_line());
        bytes
    }

    /// `RapiSendEvseState()`: an `$AT` only if something changed since the last one, and
    /// never in state 0x00 (`EVSE_STATE_UNKNOWN`) unless forced at boot (v9 `rapi_proc.cpp`
    /// l.1204–1205).
    fn at_if_changed(&mut self) -> Option<Vec<u8>> {
        if self.state == 0x00 {
            return None;
        }
        match self.at_sent {
            None => {
                // The controller reported its state before the test started.
                self.at_sent = Some(self.at_content());
                None
            }
            Some(sent) if sent == self.at_content() => None,
            Some(_) => Some(self.at_line()),
        }
    }

    /// Sleep on its own (delay timer or another reason); returns the `$AT`.
    pub fn sleep_by_itself(&mut self, now_ms: u64, cause: Cause) -> Vec<u8> {
        self.set_state(now_ms, 0xFE, cause);
        self.spontaneous_at()
    }

    /// Wake on its own (e.g. delay timer start time); returns the `$AT`.
    pub fn wake_by_itself(&mut self, now_ms: u64) -> Vec<u8> {
        self.delay_timer_valid = false;
        self.set_state(now_ms, self.awake_state, Cause::Own);
        self.spontaneous_at()
    }

    /// A local `Enable()` (button, delay timer start) from sleeping or disabled: as `$FE`,
    /// 0x00 with no `$AT` for 250 ms (25 ms in A), then the awake state and its `$AT` (delivered by
    /// [`FakeController::take_wake_at`]). Returns whether it acted (not boot-locked).
    pub fn wake_locally(&mut self, now_ms: u64, cause: Cause) -> bool {
        if !matches!(self.state, 0xFE | 0xFF)
            || self.boot_locked
            || (self.state == 0xFF && cause == Cause::DelayTimer)
        {
            return false;
        }
        self.delay_timer_valid &= cause == Cause::Button;
        self.set_state(now_ms, 0x00, cause);
        self.waking = Some((now_ms, cause));
        true
    }

    /// Enter a fault state (0x04..=0x11); returns the `$AT`.
    pub fn enter_fault(&mut self, now_ms: u64, fault: u8) -> Vec<u8> {
        self.set_state(now_ms, fault, Cause::Own);
        self.spontaneous_at()
    }

    /// Recover from a fault by itself (e.g. GFCI retry); returns the `$AT`.
    pub fn recover(&mut self, now_ms: u64) -> Vec<u8> {
        self.set_state(now_ms, self.awake_state, Cause::Own);
        self.spontaneous_at()
    }

    /// The controller ends a fault by itself through 0x00, as after an `Enable()`
    /// ([`FakeController::wake_locally`]). Returns whether it acted.
    pub fn recover_through_zero(&mut self, now_ms: u64) -> bool {
        if !matches!(self.state, 0x04..=0x11) {
            return false;
        }
        self.set_state(now_ms, 0x00, Cause::Own);
        self.waking = Some((now_ms, Cause::Own));
        true
    }

    /// Front button press; nothing without a button. Disabled (`$GE` flag 0x8000, `$FF B 0`): the press is only sent
    /// as `$AN 0` (short) or `$AN 1` (long). Enabled: a short press toggles sleep locally
    /// and is reported by `$AT`; a long press opens the menu (not modelled, nothing sent).
    /// Boot-locked, `setup()` only loops on `ProcessInputs()` (v9 `main.cpp` l.2507) and
    /// `Update()` does not run, so a press toggles between 0xFE and 0x00 (`DoShortPress()`,
    /// `main.cpp` l.2148): from 0xFE, `Enable()` leaves the controller in 0x00 with its
    /// relay open and sends no `$AT` (`J1772EvseController.cpp` l.710); from 0x00,
    /// `Sleep()` (l.748) sends its `$AT` only if it differs from the last one sent
    /// (`RapiSendEvseState()` not forced, `rapi_proc.cpp` l.1192).
    pub fn press_button(&mut self, now_ms: u64, long_press: bool) -> Vec<u8> {
        if self.button == FrontButton::Absent {
            return Vec::new();
        }
        if self.ge_flags & 0x8000 != 0 {
            return line(if long_press { "AN 1" } else { "AN 0" });
        }
        if long_press {
            return Vec::new();
        }
        if self.boot_locked {
            return match self.state {
                0xFE => {
                    self.set_state(now_ms, 0x00, Cause::Button);
                    self.silent_presses.push(now_ms);
                    Vec::new()
                }
                0x00 => {
                    self.set_state(now_ms, 0xFE, Cause::Button);
                    let mut bytes = core::mem::take(&mut self.deferred_at);
                    match self.at_if_changed() {
                        Some(at) => bytes.extend(at),
                        None => self.silent_presses.push(now_ms),
                    }
                    bytes
                }
                _ => Vec::new(),
            };
        }
        match self.state {
            0xFF => {
                self.wake_locally(now_ms, Cause::Button);
                return Vec::new();
            }
            0xFE => self.set_state(now_ms, self.awake_state, Cause::Button),
            0x01..=0x03 => self.set_state(now_ms, 0xFE, Cause::Button),
            _ => return Vec::new(),
        }
        self.spontaneous_at()
    }

    /// The latest change into sleeping, if the controller sleeps now.
    pub fn sleep_cause(&self) -> Option<Cause> {
        if self.state != 0xFE {
            return None;
        }
        self.transitions
            .iter()
            .rev()
            .find(|t| t.to == 0xFE)
            .map(|t| t.cause)
    }

    /// Answer one frame. Panics on a malformed frame: the link must emit only valid ones.
    pub fn on_frame(&mut self, now_ms: u64, frame: &[u8]) -> Vec<u8> {
        self.on_frame_chunks(now_ms, frame).concat()
    }

    /// Answer one frame as the rx chunks Nova receives, in order: a deferred `$AT` of the
    /// previous command first, then the reply with its trailing `$AT` (same chunk), or the
    /// `$AT` then the reply (two chunks) in the `at_before_reply` case.
    pub fn on_frame_chunks(&mut self, now_ms: u64, frame: &[u8]) -> Vec<Vec<u8>> {
        self.tick(now_ms);
        let (body, seq) = parse_frame(frame);
        if self.in_post && !self.mute {
            // Logged when the controller runs it, after `$AB`. Every frame is kept (the
            // real receive buffer may drop some): the conservative side for the oracles.
            self.post_rx.push((frame.to_vec(), self.from_console));
            return Vec::new();
        }
        self.log.push((now_ms, body.clone()));
        if self.mute {
            // Cut line: what the controller sends is lost too.
            self.deferred_at.clear();
            return Vec::new();
        }
        let mut chunks = vec![core::mem::take(&mut self.deferred_at)];
        let tokens: Vec<&str> = body.split(' ').collect();
        let answer = self.answer(now_ms, &tokens, seq);
        let trailing = if self.at_events {
            self.at_if_changed()
        } else {
            None
        };
        let trailing = trailing.filter(|_| !core::mem::take(&mut self.drop_next_at));
        match trailing {
            Some(at) if self.at_before_reply => chunks.extend([at, answer]),
            Some(at) if self.late_at => {
                chunks.push(answer);
                self.deferred_at = at;
            }
            Some(at) => chunks.push([answer, at].concat()),
            None => chunks.push(answer),
        }
        chunks.retain(|c| !c.is_empty());
        chunks
    }

    fn answer(&mut self, now_ms: u64, tokens: &[&str], seq: u8) -> Vec<u8> {
        let name = tokens[0];
        let asked = self.overrides.iter().position(|(n, _)| *n == name);
        let asked = asked.map(|i| self.overrides.remove(i).1);
        if let Some(o) = asked.or_else(|| self.display.failure(name)) {
            return match o {
                Override::Mute => Vec::new(),
                Override::BareNak => line("NK"),
                Override::Ok(data) => reply(true, data, seq),
                Override::Nk(data) => {
                    self.refused_reads += u32::from(is_essential_read(name));
                    reply(false, data, seq)
                }
                Override::ReplyLost => {
                    let _ = self.execute(now_ms, tokens);
                    Vec::new()
                }
                Override::Corrupt => {
                    let (ok, data) = self.execute(now_ms, tokens);
                    let mut l = reply(ok, &data, seq);
                    // `^XK\r`: flip one checksum digit.
                    let i = l.len() - 2;
                    l[i] = if l[i] == b'0' { b'1' } else { b'0' };
                    l
                }
            };
        }
        if self.absent.contains(&name) {
            self.refused_reads += u32::from(is_essential_read(name));
            return reply(false, "", seq);
        }
        if tokens == ["FR"] {
            // `Reboot()`: no reply, `$AB` after the POST (the test delivers the boot).
            self.restarts_requested.push(now_ms);
            return Vec::new();
        }
        let (ok, data) = self.execute(now_ms, tokens);
        reply(ok, &data, seq)
    }

    /// `GetChargingCurrent()` (see `gg_measured_ma`).
    fn charging_current(&mut self, now_ms: u64) -> i32 {
        if let Some(none) = self.gg_ma.filter(|ma| *ma < 0) {
            return none;
        }
        let relay_still_closed = self.state == 0xFE
            && self
                .transitions
                .last()
                .is_some_and(|t| t.from == 0x03 && now_ms.saturating_sub(t.at_ms) < 3_000);
        if self.state == 0x03 {
            self.gg_measured_ma = self.gg_ma.unwrap_or(i32::from(self.capacity_a) * 1000);
        } else if !relay_still_closed {
            self.gg_measured_ma = 0;
        }
        self.gg_measured_ma
    }

    /// Who causes a state change made by the command being executed.
    fn command_cause(&self) -> Cause {
        if self.from_console {
            Cause::Console
        } else {
            Cause::Nova
        }
    }

    fn execute(&mut self, now_ms: u64, tokens: &[&str]) -> (bool, String) {
        if let Some(ok) = self.display.execute(tokens, is_fault(self.state)) {
            return (ok, String::new());
        }
        let hb = |c: &FakeController| {
            format!("{} {} {}", c.hb_interval_s, c.hb_fallback_a, c.hb_trigger)
        };
        match tokens {
            ["GV"] => (true, format!("{} 5.2.1", self.version)),
            ["GY"] if self.heartbeat_supported => (true, hb(self)),
            ["SY"] if self.heartbeat_supported => {
                self.hb_last_pulse_ms = now_ms;
                (self.hb_trigger != 2, hb(self))
            }
            ["SY", i, a] if self.heartbeat_supported => {
                self.hb_interval_s = i.parse().unwrap();
                self.hb_fallback_a = a.parse().unwrap();
                self.hb_trigger = 0;
                self.hb_last_pulse_ms = now_ms;
                (true, hb(self))
            }
            ["SV", mv] if !self.voltmeter => {
                let mv: u32 = mv.parse().unwrap();
                self.voltage_mv = if self.sv_whole_volts {
                    mv / 1000 * 1000
                } else {
                    mv
                };
                self.voltage_from_nova = true;
                (true, String::new())
            }
            ["GE"] => (true, format!("{} {:04x}", self.capacity_a, self.ge_flags)),
            ["GC"] => {
                let hw = self.hardware_max_a();
                (true, format!("6 {hw} {} {}", self.capacity_a, self.max_a()))
            }
            ["GA"] => {
                let [scale, offset] = self.calibration;
                (true, format!("{scale} {offset}"))
            }
            // Cut to 16 bits, and always `$OK`.
            ["SA", scale, offset] => {
                let cut = |v: &str| v.parse::<i64>().unwrap() as i16;
                self.calibration = [cut(scale), cut(offset)];
                (true, String::new())
            }
            ["FC"] => {
                self.fault_counts = [0; 3];
                (true, String::new())
            }
            ["S0", mono] => {
                self.ge_flags &= !0x0100;
                self.ge_flags |= if *mono == "0" { 0x0100 } else { 0 };
                (true, String::new())
            }
            ["SL", level @ ("1" | "2")] => {
                if (*level == "2") != (self.ge_flags & 0x0001 != 0) {
                    core::mem::swap(&mut self.eeprom_max_a, &mut self.other_level_max_a);
                }
                self.ge_flags = (self.ge_flags & !0x0001) | 0x0020 | u16::from(*level == "2");
                self.change_service_level();
                (true, String::new())
            }
            ["SC", n, "M"] => {
                let unset = self.hw_max_a == 80;
                if unset {
                    self.hw_max_a = n.parse().unwrap();
                    self.capacity_a = self.capacity_a.min(self.hw_max_a);
                }
                (unset, self.hw_max_a.to_string())
            }
            // The current at once, and what the controller keeps.
            ["SC", n] => {
                let n: u8 = n.parse().unwrap();
                if self.too_hot && n > self.capacity_a {
                    return (false, self.capacity_a.to_string());
                }
                self.eeprom_max_a = n.min(self.hardware_max_a());
                self.capacity_a = self.max_a();
                (self.capacity_a == n, self.capacity_a.to_string())
            }
            ["G0"] if self.state == 0xFF => (true, "2".to_string()),
            ["G0"] => (true, u8::from(self.vflags() & 0x0100 != 0).to_string()),
            ["GS"] => (
                true,
                format!(
                    "{:02x} {} {:02x} {:04x}",
                    self.state,
                    self.elapsed_s,
                    self.pilot(),
                    self.vflags()
                ),
            ),
            ["GG"] => {
                self.last_gg_from_nova = Some(self.voltage_from_nova && !self.voltmeter);
                let mv = if self.voltmeter {
                    238_000
                } else {
                    self.voltage_mv
                };
                let ma = self.charging_current(now_ms);
                (true, format!("{ma} {mv}"))
            }
            ["GU"] => (true, "3600 12".to_string()),
            ["GP"] => {
                let [a, b, c] = self.temperatures_dc;
                (true, format!("{a} {b} {c}"))
            }
            ["GF"] => {
                let [a, b, c] = self.fault_counts;
                (true, format!("{a:x} {b:x} {c:x}"))
            }
            ["SC", n, "V"] => {
                let n: u8 = n.parse().unwrap();
                if self.too_hot && n > self.capacity_a {
                    (false, self.capacity_a.to_string())
                } else if n > self.volatile_max_a() {
                    self.capacity_a = self.volatile_max_a();
                    (false, self.capacity_a.to_string())
                } else {
                    self.capacity_a = n;
                    (true, n.to_string())
                }
            }
            ["FS"] => {
                self.set_state(now_ms, 0xFE, self.command_cause());
                (true, String::new())
            }
            // `Disable()` (`rapi_proc.cpp` l.304): state 0xFF, relay open.
            ["FD"] => {
                // Judge it at execution, including a frame buffered during the POST.
                if !self.from_console {
                    assert!(!self.relay_closed(), "Nova disabled under load at {now_ms}");
                }
                self.set_state(now_ms, 0xFF, self.command_cause());
                (true, String::new())
            }
            ["FE"] => {
                // `Enable()` acts from sleeping and from disabled (l.308).
                if matches!(self.state, 0xFE | 0xFF) {
                    // `Enable()` leaves 0x00 for `Update()` to leave after 250 ms, which a
                    // boot-locked controller does not run before `$SB` (`rapi_proc.cpp`
                    // l.309): its relay stays open.
                    let cause = self.command_cause();
                    if self.immediate_wake && !self.boot_locked {
                        self.set_state(now_ms, 0x00, cause);
                        self.set_state(now_ms, self.awake_state, cause);
                    } else {
                        self.set_state(now_ms, 0x00, cause);
                        if !self.boot_locked {
                            self.waking = Some((now_ms, cause));
                        }
                    }
                }
                (true, String::new())
            }
            ["FF", "B", _] if matches!(self.button, FrontButton::Absent | FrontButton::Old) => {
                (false, String::new())
            }
            ["FF", "B", _] if self.button == FrontButton::Kept => {
                self.ff_received += 1;
                self.mute |= self.mute_after_ff_b;
                (true, String::new())
            }
            ["FF", letter, v] => {
                self.ff_received += 1;
                let v9_only = matches!(*letter, "L" | "O" | "P" | "Z");
                match ff_letter(letter) {
                    Some((bit, inverted, _)) if !(self.v8() && v9_only) => {
                        let enabled = *v == "1";
                        let bit = match (*letter, self.shared_over_current) {
                            ("O", true) => 0x0400,
                            ("O", false) => 0x4000,
                            _ => bit,
                        };
                        if enabled != inverted {
                            self.ge_flags |= bit;
                        } else {
                            self.ge_flags &= !bit;
                        }
                        if *letter == "L" {
                            self.boot_lock_enabled = enabled;
                            // Nothing shows until a restart. Off, the real one also ends its wait at
                            // once, with the flag still shown: not modelled, so asleep only.
                        }
                        (true, String::new())
                    }
                    _ => (false, String::new()),
                }
            }
            ["SB"] => {
                if matches!(self.state, 0x04..=0x11) {
                    (true, "1".to_string())
                } else {
                    self.boot_locked = false;
                    if self.state == 0x00 {
                        // Boot lock released: the controller starts, unless it sleeps.
                        self.set_state(now_ms, self.awake_state, Cause::Nova);
                    }
                    (true, "0".to_string())
                }
            }
            _ => (false, String::new()),
        }
    }
}

/// The reads without which Nova reports an unsupported controller.
pub fn is_essential_read(body: &str) -> bool {
    matches!(body, "GV" | "GE" | "GC" | "GS")
}

/// A received line `$<body>^XK\r`.
pub fn line(body: &str) -> Vec<u8> {
    let mut l = format!("${body}").into_bytes();
    let sum = checksum(&l);
    l.extend_from_slice(format!("^{sum:02X}\r").as_bytes());
    l
}

/// A synced `$SV` is taken at most this long after the matching `$GG` reply (design D3).
pub const SV_WINDOW_MS: u64 = 50;

/// Change `m2-grid-voltage` (L8 oracle in the property tests): hold the next `$GG` in
/// flight, let `prepare` change the link's inputs (a target, the voltage), then deliver the
/// reply the controller would give, so a control frame and a `$SV` can be due in the same
/// slot. False when no `$GG` was taken within 2000 ms (link down, controller booting).
pub fn hold_gg_then(h: &mut Harness, prepare: impl FnOnce(&mut Harness)) -> bool {
    if h.ctl.has_override("GG") {
        return false;
    }
    h.ctl.override_next("GG", Override::Mute);
    let end = h.now + 2000;
    while h.ctl.has_override("GG") {
        if h.now >= end {
            return false;
        }
        h.advance(10);
    }
    let Some(gg) = h.sent.last().filter(|s| s.body == "GG").cloned() else {
        return false;
    };
    prepare(h);
    let c = &mut h.ctl;
    let ma = if c.state == 0x03 {
        u32::from(c.capacity_a) * 1000
    } else {
        0
    };
    let mv = if c.voltmeter { 238_000 } else { c.voltage_mv };
    c.last_gg_from_nova = Some(c.voltage_from_nova && !c.voltmeter);
    h.inject(&line(&format!("OK {ma} {mv} :{:02X}", gg.seq)));
    true
}

/// The bytes of a controller boot without its `$AB` line (corrupted on the wire).
pub fn without_boot_notice(bytes: &[u8]) -> Vec<u8> {
    bytes
        .split_inclusive(|&b| b == b'\r')
        .filter(|l| !l.windows(3).any(|w| w == b"$AB"))
        .flatten()
        .copied()
        .collect()
}

fn reply(ok: bool, data: &str, seq: u8) -> Vec<u8> {
    let status = if ok { "OK" } else { "NK" };
    if data.is_empty() {
        line(&format!("{status} :{seq:02X}"))
    } else {
        line(&format!("{status} {data} :{seq:02X}"))
    }
}

/// Split an emitted frame into its body (`SC 16 V`) and sequence id, checking the framing.
pub fn parse_frame(frame: &[u8]) -> (String, u8) {
    let text = std::str::from_utf8(frame).expect("ASCII frame");
    let text = text.strip_suffix('\r').expect("CR terminator");
    assert!(!text.contains(['\r', '\n']), "single line: {text:?}");
    let (covered, sum) = text.rsplit_once('^').expect("checksum");
    assert_eq!(
        u8::from_str_radix(sum, 16).expect("hex checksum"),
        checksum(covered.as_bytes()),
        "checksum of {text:?}"
    );
    let covered = covered.strip_prefix('$').expect("starts with $");
    let (body, seq) = covered.rsplit_once(" :").expect("sequence id");
    (
        body.to_string(),
        u8::from_str_radix(seq, 16).expect("hex seq"),
    )
}

#[derive(Clone, Debug)]
pub struct Sent {
    pub at_ms: u64,
    pub body: String,
    pub seq: u8,
}

#[derive(Clone, Debug)]
pub struct Logged {
    pub at_ms: u64,
    /// Number of frames sent when the event was drained (orders events among frames).
    pub sent_before: usize,
    pub event: LinkEvent,
}

/// A core that computes its target from the link at each refresh. Returns the target and
/// the highest current it permits (mA). While synced, every `$SC n V` must satisfy
/// n × 1000 ≤ the value of the latest refresh. The re-send after a controller reboot
/// (link not synced, core targets ignored) is checked against the value that came with
/// the target in force instead (and against 6 A when not vouched for, see
/// `check_invariants`): a resolution below 6 A while the link is down is a pause the link
/// has not accepted yet.
pub type CoreFn = Box<dyn FnMut(&Link, u64) -> (TargetKind, u32)>;

/// Link + fake controller + virtual clock + a simple core that refreshes its target at
/// 1 Hz and right after every `Synced`.
pub struct Harness {
    pub link: Link,
    pub ctl: FakeController,
    pub now: u64,
    pub sent: Vec<Sent>,
    pub events: Vec<Logged>,
    /// Fixed core target. Ignored when `core_fn` is set.
    pub core: Option<TargetKind>,
    /// Computed core target (e.g. the constraint resolver).
    pub core_fn: Option<CoreFn>,
    /// Ceiling returned by the last `core_fn` call.
    pub core_ceiling_ma: Option<u32>,
    /// Ceiling of the last target the link accepted (the target in force).
    pub accepted_ceiling_ma: Option<u32>,
    next_core_ms: u64,
    /// Last time a target was handed over while it could be accepted.
    pub last_accepted_ms: Option<u64>,
    /// The target in force as the harness handed it in (normalized like the link does):
    /// the checker does not trust the link's own `target_in_force()`.
    accepted: Option<Target>,
    /// The last `$GY` reply did not echo `<interval> 6` and only `$SY` frames followed:
    /// the resync may configure the heartbeat.
    gy_mismatch: bool,
    /// The reboot reported a POST failure, or was detected without `$AB` (state unknown):
    /// no `$FS` re-send. Reset when the re-send window ends. Judged in stream order: the
    /// latest of a lost-reboot detection and an `$AB` wins.
    no_fs_resend: bool,
    /// Postcode of the last `$AB` delivered, re-applied when its `ControllerRebooted`
    /// is drained: a lost reboot detected earlier in the same chunk is drained after
    /// `deliver` saw the `$AB`, and must not outlive it.
    last_ab_postcode: Option<u8>,
    /// Last `$GE` answered `$OK` while synced: (generation, flags, index in `sent`).
    last_ge: Option<(u32, u16, usize)>,
    /// Index in `sent` of the last `$FF`.
    last_ff: Option<usize>,
    /// Mirror of the link's line reader over every byte delivered to it: tells the
    /// harness when a reply (or `$AB`) may have closed the command in flight.
    rx_mirror: LineReader,
    /// Emission time of the last frame not closed by a reply or `$AB` yet.
    outstanding_since_ms: Option<u64>,
    /// `$GE` emitted while synced and not answered yet: (generation, index in `sent`).
    pending_ge: Option<(u32, usize)>,
    /// A `ControllerRebooted` was drained and only the target re-send was emitted since.
    resend_window: bool,
    /// The link was synced with a fresh current-generation target when the last bytes
    /// were delivered, i.e. when a reboot in them was detected.
    vouched_at_delivery: bool,
    /// Bound of the post-reboot re-send: 6 A (comms-loss value) unless vouched, and for a retry.
    resend_cap_a: u8,
    /// Mirror of the controller state as delivered to the link (`$AT`, or a `$GS` reply
    /// matched within its reply timeout): (state, time). Independent of the link.
    pub seen_state: Option<(u8, u64)>,
    /// Reply to the last frame was a qualifying $GS, with no later state event.
    can_disable: bool,
    /// Last $FD was Nova's, not the console's.
    pub own_disable: bool,
    /// No `$FE` of Nova's before: the time that the target asked for, from the last `$FD` of
    /// Nova's, unless it was refused or a `$GS` showed it without effect.
    fe_not_before_ms: u64,
    /// The latest delivered vflags show the boot lock, and no `$SB` was answered `$OK 0`
    /// since. Set by `$AB` (unknown until the resync `$GS`).
    lock_shown: bool,
    /// Time of the last `Synced` event: the target TTL counts from it when no target of
    /// that generation was accepted.
    pub synced_at_ms: Option<u64>,
    /// An `$AT 00` with the boot-lock flag (the controller's `Init()`, before its POST) was
    /// delivered and neither its `$AB` nor a `ControllerRebooted` since: a `$SB` would run
    /// right after `$AB`, before the post-boot re-send and resync.
    boot_reported: bool,
    /// A `$SB` was sent and got no final answer (a reply with its sequence id), and no
    /// `$GS` was answered since, nor a reboot handled.
    sb_unanswered: bool,
    /// The oracle of a `$SB` under a pause.
    pause_release: PauseRelease,
    /// How many of them were sent.
    pub pause_releases: u32,
    /// Last frame sent, link or console, and whether it was the console's: replies are
    /// matched against it.
    last_frame: Option<(Sent, bool)>,
    /// Console frames sent (change `m1-debug-console`), apart from `sent`.
    pub console_sent: Vec<ConsoleSent>,
    /// Console outcomes in the order they ended, with their time.
    pub console_outcomes: Vec<(u64, ConsoleOutcome)>,
    /// The guard inputs handed to the link (the charger's role in these tests).
    pub console_limits: ConsoleLimits,
    /// A test handed limits in: from then on they go with every console submit. Until
    /// then the link has none (no effective cap, as a link driven without a charger).
    limits_handed: bool,
    next_console_id: u32,
    /// Index in `console_sent` of the first frame of the current Nova run: the console
    /// spacing checks start again with a new link.
    console_floor: usize,
    /// Re-apply tags: (index in `sent`, console request id).
    pub reapplied: Vec<(usize, u32)>,
    /// Task 2.4: a console read is kept pending throughout (see [`Harness::flood`]).
    pub console_flood: bool,
    flood_pending: Option<u32>,
    /// Failure injection: the answer to the next frame reaches the link this much later
    /// (past the reply timeout it is stale).
    pub delay_next_reply_ms: Option<u64>,
    /// A delayed answer and its delivery time.
    pending_rx: Option<(u64, Vec<Vec<u8>>)>,
    /// Change `m2-grid-voltage`: the effective voltage handed to the link
    /// ([`Harness::set_voltage`]), in range.
    pub voltage_input_mv: u32,
    /// When this link run sent its last `$SV` (L2).
    last_sv_ms: Option<u64>,
    /// Values of the `$SV` frames sent since the last reboot handled, `Down` or Nova restart
    /// (L7: a synced `$SV` follows a `$GG` reply showing one of them).
    sv_values_this_boot: Vec<u32>,
    /// The reply with the sequence id of the last frame, within its timeout: (kind, data).
    last_answer: Option<(u64, ReplyKind, String)>,
    /// A synced `$SV` was answered at the instant it was sent, its reply alone on the wire:
    /// a control frame taken right after it was due before it (L8).
    sv_quiet_answer_ms: Option<u64>,
    /// The screen wanted, if any, the display commands sent (apart from `sent`) and their rules.
    pub display: DisplayWatch,
    /// Applied to the controller right before it receives the next link frame of this name.
    pub before_frame: Option<(&'static str, FrameHook)>,
    /// The independent voltage-check model, for tests where `$GG` is the only lost-reboot
    /// detector (see [`voltage::Model`]).
    pub voltage_model: Option<voltage::Model>,
    /// Outcomes of the accepted installer commands, with their time (change
    /// `m3-cable-current-detection`).
    pub installer_outcomes: Vec<(u64, InstallerOutcome)>,
    /// The installer command accepted last, until its outcome.
    installer: Option<InstallerWrite>,
    /// The last answers delivered to the link, resyncs included, that show what an installer command
    /// sets.
    reads: Reads,
    /// The current to put back after an installer write that changes it (change
    /// `m3-controller-installer-tools`, D2): what the next frame must be.
    put_back: Option<PutBack>,
    /// A stuck relay was reported, and nothing since that rules it out (D13).
    relay_seen: bool,
    /// An `$AB` was delivered to this run of Nova.
    boot_heard: bool,
    /// When the link last reported a reboot.
    rebooted_at_ms: Option<u64>,
}

/// Answers of the controller, each with the index in `sent` of its command.
#[derive(Clone, Copy, Debug, Default)]
struct Reads {
    /// The last answered `$GS`.
    status: Option<usize>,
    flags: Option<(usize, u16)>,
    /// Hardware maximum and maximum.
    currents: Option<(usize, u8, u8)>,
    calibration: Option<(usize, i32, i32)>,
    counters: Option<(usize, [u32; 3])>,
}

#[derive(Clone, Copy, Debug)]
struct PutBack {
    /// The current that the controller had before the write, as last delivered to the link.
    read_a: Option<u8>,
    /// The maximum written, `None` for a service level.
    written_a: Option<u8>,
    /// One of these frames failed: 6 A from then on.
    retried: bool,
}

/// An installer command as the harness knows it: what may be written, and when.
#[derive(Clone, Debug)]
pub struct InstallerWrite {
    command: InstallerCommand,
    /// The one frame body it may give.
    body: String,
    submitted_at_ms: u64,
    /// Length of `sent` at the submission.
    from: usize,
    grant_expires_ms: u64,
    written: bool,
    /// Index in `sent` of its frame.
    written_at: Option<(usize, u64)>,
    /// The last frame is a `$GS` sent since the submission.
    asked: bool,
    /// Its answer, and every `$AT` since, allow the write.
    allowed: bool,
}

/// The frame body of an installer command, from the RAPI documentation.
pub fn installer_body(command: InstallerCommand) -> String {
    use rapi::link::SafetyCheck::*;
    match command {
        InstallerCommand::SetCurrentPersistent(a) => format!("SC {a}"),
        InstallerCommand::SetHardwareMax(a) => format!("SC {a} M"),
        InstallerCommand::HeartbeatAck => panic!("never sent"),
        InstallerCommand::SetCableDetection(on) => format!("FF P {}", u8::from(on)),
        InstallerCommand::SetSafetyCheck(check, on) => {
            let letter = match check {
                Diode => "D",
                Vent => "V",
                Ground => "G",
                StuckRelay => "R",
                GfiSelfTest => "F",
                Temperature => "T",
                OverCurrent => "O",
                BootLock => "L",
            };
            format!("FF {letter} {}", u8::from(on))
        }
        InstallerCommand::SetServiceLevel(ServiceLevel::L1) => "SL 1".to_string(),
        InstallerCommand::SetServiceLevel(ServiceLevel::L2) => "SL 2".to_string(),
        InstallerCommand::SetCalibration { scale, offset_ma } => format!("SA {scale} {offset_ma}"),
        InstallerCommand::SetDisplayType(DisplayType::Monochrome) => "S0 0".to_string(),
        InstallerCommand::SetDisplayType(DisplayType::Colour) => "S0 1".to_string(),
        InstallerCommand::ResetFaultCounters => "FC".to_string(),
        InstallerCommand::RestartController => "FR".to_string(),
    }
}

/// Bodies that only an installer command gives (`$FR` is the console's too).
pub fn is_installer_body(body: &str) -> bool {
    let name = body.split(' ').next();
    match name {
        Some("SC") => !body.ends_with(" V"),
        Some("FF") => !body.starts_with("FF B "),
        _ => matches!(name, Some("SL" | "SA" | "S0" | "FC" | "FR")),
    }
}

/// `$SC <n>` and `$SL`: the controller applies another current at once.
fn sets_a_current(body: &str) -> bool {
    body.starts_with("SL ") || (body.starts_with("SC ") && !body.ends_with(['V', 'M']))
}

/// Independent copy of the rules for a write (changes `m3-cable-current-detection`, D2, and
/// `m3-controller-installer-tools`, D3, D9): no vehicle and the boot lock released in A or asleep
/// (the service level asleep only), or one of the faces of the fault that the setting itself causes.
pub fn installer_may_write(body: &str, state: u8, vflags: u16) -> bool {
    let (vehicle, locked) = (vflags & 0x0100 != 0, vflags & 0x4000 != 0);
    // A delay timer may end the sleep; a hard fault may be a relay that is stuck.
    let (timer, hard_fault) = (vflags & 0x1000 != 0, vflags & 0x0002 != 0);
    let unsafe_now = match body {
        "SL 1" | "SL 2" | "FF L 0" => timer,
        "FF R 0" => hard_fault && state != 0x08,
        _ => false,
    };
    let start = state == 0x00 || (state == 0xFE && locked);
    let own_fault = match body {
        "FF P 0" => state == 0x0F || start,
        "FF F 0" => state == 0x09 || start,
        "FF G 0" => state == 0x07 || start,
        "FF T 0" => state == 0x0A || start,
        "FF R 0" => state == 0x08,
        "FF L 0" => state == 0xFE && locked,
        _ => false,
    };
    let quiet = !locked && (state == 0xFE || (state == 0x01 && !body.starts_with("SL ")));
    !vehicle && !unsafe_now && (own_fault || quiet)
}

/// Independent copy of the rule for a restart (D13). `relay_checked`: by the `$GE` sent for it.
pub fn may_restart(
    state: u8,
    vflags: u16,
    relay_checked: bool,
    relay_seen: bool,
    boot_heard: bool,
) -> bool {
    let flag = |bit: u16| vflags & bit != 0;
    let fault = matches!(state, 0x05..=0x0B | 0x0E..=0x11);
    let charging = state == 0x03 || flag(0x0040);
    let vehicle_fault = flag(0x0100) && (fault || flag(0x0002) || flag(0x0080));
    let relay = state == 0x08 || relay_seen;
    let relay_hidden = relay && (!relay_checked || flag(0x0100));
    let may_hide = !relay_checked && (!boot_heard || flag(0x0002));
    let known = match state {
        0x00 | 0xFE | 0xFF => relay || !may_hide,
        0x01 | 0x02 => true,
        _ => fault,
    };
    known && !charging && !vehicle_fault && !relay_hidden
}

/// A stuck relay stays seen until a state that only the main loop of the controller gives.
fn note_relay(relay_seen: &mut bool, state: u8) {
    match state {
        0x08 => *relay_seen = true,
        0x01 | 0x02 => *relay_seen = false,
        _ => {}
    }
}

/// A console frame as sent.
#[derive(Clone, Debug)]
pub struct ConsoleSent {
    pub at_ms: u64,
    pub body: String,
    pub seq: u8,
    pub id: u32,
}

/// Change `m1-debug-console` task 2.4: the scenario tests of this crate re-run with a
/// console read pending throughout when compiled into the `console_flood` test binary.
pub fn flood_binary() -> bool {
    module_path!().starts_with("console_flood")
}

/// Change `m4-controller-display` task 1.1: the same with a display whose text changes on every
/// turn, in the `display_flood` test binary and the unit tests of the installer commands.
pub fn display_flood_binary() -> bool {
    module_path!().contains("display_flood")
}

impl Harness {
    pub fn new(cfg: LinkConfig, ctl: FakeController) -> Harness {
        let link = Link::new(cfg);
        let cfg = *link.config();
        Harness {
            link,
            ctl,
            now: 0,
            sent: Vec::new(),
            events: Vec::new(),
            core: None,
            next_core_ms: 0,
            last_accepted_ms: None,
            accepted: None,
            gy_mismatch: false,
            no_fs_resend: false,
            last_ab_postcode: None,
            last_ge: None,
            last_ff: None,
            rx_mirror: LineReader::new(),
            outstanding_since_ms: None,
            pending_ge: None,
            resend_window: false,
            vouched_at_delivery: false,
            resend_cap_a: 6,
            seen_state: None,
            can_disable: false,
            own_disable: false,
            fe_not_before_ms: 0,
            lock_shown: false,
            core_fn: None,
            core_ceiling_ma: None,
            accepted_ceiling_ma: None,
            synced_at_ms: None,
            boot_reported: false,
            sb_unanswered: false,
            pause_release: PauseRelease::default(),
            pause_releases: 0,
            last_frame: None,
            console_sent: Vec::new(),
            console_outcomes: Vec::new(),
            console_limits: ConsoleLimits::default(),
            limits_handed: false,
            next_console_id: 0,
            console_floor: 0,
            reapplied: Vec::new(),
            console_flood: flood_binary(),
            flood_pending: None,
            delay_next_reply_ms: None,
            pending_rx: None,
            voltage_input_mv: cfg.voltage_mv,
            last_sv_ms: None,
            sv_values_this_boot: Vec::new(),
            last_answer: None,
            sv_quiet_answer_ms: None,
            display: DisplayWatch::new(display_flood_binary().then(|| changing_screen(1))),
            before_frame: None,
            voltage_model: None,
            installer_outcomes: Vec::new(),
            installer: None,
            reads: Reads::default(),
            put_back: None,
            relay_seen: false,
            boot_heard: false,
            rebooted_at_ms: None,
        }
    }

    /// Default config, core running at `core`, started and synced at t = 0.
    pub fn started(ctl: FakeController, core: Option<TargetKind>) -> Harness {
        let mut h = Harness::new(LinkConfig::default(), ctl);
        h.core = core;
        h.start();
        h
    }

    pub fn start(&mut self) {
        self.link.handle_tick(self.now);
        self.pump();
    }

    /// Nova reboot: a fresh link, same controller and clock.
    pub fn restart_nova(&mut self) {
        let cfg = *self.link.config();
        self.link = Link::new(cfg);
        // The charger hands its limits in on every turn, a new link included.
        if self.limits_handed {
            self.link.set_console_limits(self.console_limits);
        }
        self.last_accepted_ms = None;
        self.accepted = None;
        self.accepted_ceiling_ma = None;
        self.outstanding_since_ms = None;
        self.resend_window = false;
        self.gy_mismatch = false;
        self.seen_state = None;
        self.can_disable = false;
        self.own_disable = false;
        self.fe_not_before_ms = 0;
        self.synced_at_ms = None;
        self.boot_reported = false;
        self.sb_unanswered = false;
        self.pause_release = PauseRelease::default();
        self.last_frame = None;
        self.display.restart();
        self.flood_pending = None;
        self.installer = None;
        self.reads = Reads::default();
        self.put_back = None;
        self.relay_seen = false;
        self.boot_heard = false;
        self.console_floor = self.console_sent.len();
        // RAM only: the new link starts from the configured voltage.
        self.voltage_input_mv = cfg.voltage_mv;
        self.last_sv_ms = None;
        self.sv_values_this_boot.clear();
        self.last_answer = None;
        self.sv_quiet_answer_ms = None;
        if let Some(m) = self.voltage_model.as_mut() {
            m.restart();
        }
        self.start();
    }

    /// Hand the effective grid voltage to the link (the charger does it on every turn),
    /// without taking any frame.
    pub fn set_voltage(&mut self, mv: u32) {
        if (MIN_VOLTAGE_MV..=MAX_VOLTAGE_MV).contains(&mv) {
            self.voltage_input_mv = mv;
        }
        self.link.set_voltage(mv);
    }

    pub fn set_target(&mut self, kind: TargetKind) {
        let generation = self.link.snapshot().sync_generation;
        self.set_target_gen(generation, kind);
    }

    pub fn request_feature(
        &mut self,
        feature: Feature,
        enabled: bool,
    ) -> Result<RequestId, Rejected> {
        let r = self.link.request_feature(self.now, feature, enabled);
        self.pump();
        r
    }

    /// Submit an installer command, then exchange frames.
    pub fn installer(
        &mut self,
        command: InstallerCommand,
        grant: InstallerGrant,
    ) -> Result<(), InstallerOutcome> {
        let r = self.installer_only(command, grant);
        self.pump();
        r
    }

    /// Submit without taking any frame.
    pub fn installer_only(
        &mut self,
        command: InstallerCommand,
        grant: InstallerGrant,
    ) -> Result<(), InstallerOutcome> {
        let grant_expires_ms = grant.expires_ms();
        let send_by_ms = self.now + INSTALLER_SEND_WINDOW_MS;
        let r = self
            .link
            .submit_installer(self.now, command, grant, send_by_ms);
        if r.is_ok() {
            self.installer = Some(InstallerWrite {
                command,
                body: installer_body(command),
                submitted_at_ms: self.now,
                from: self.sent.len(),
                grant_expires_ms,
                written: false,
                written_at: None,
                asked: false,
                allowed: false,
            });
        }
        r
    }

    fn drain_installer_outcome(&mut self) {
        if let Some(outcome) = self.link.take_installer_outcome() {
            let w = self.installer.take().expect("an accepted command");
            let not_written = matches!(
                outcome,
                InstallerOutcome::NotSent(_) | InstallerOutcome::AlreadySet
            );
            assert_eq!(w.written, !not_written, "{outcome:?} for {w:?}");
            let restart = w.command == InstallerCommand::RestartController;
            match outcome {
                InstallerOutcome::Applied if restart => {
                    let (_, sent_at_ms) = w.written_at.expect("written");
                    let started = self
                        .rebooted_at_ms
                        .is_some_and(|at| (sent_at_ms..=sent_at_ms + 20_000).contains(&at));
                    assert!(started, "done without a start: {w:?}");
                }
                InstallerOutcome::Refused => assert!(!restart, "a restart has no refusal"),
                // Never on a reading older than the write, nor than the submission (I3).
                InstallerOutcome::Applied | InstallerOutcome::AlreadySet => {
                    let since = w.written_at.map_or(w.from, |(index, _)| index);
                    let shown = self.shown(w.command);
                    assert!(
                        shown.is_some_and(|(index, shown)| index >= since && shown),
                        "{outcome:?} on {shown:?} for {w:?}"
                    );
                }
                InstallerOutcome::Unknown | InstallerOutcome::NotSent(_) => {}
            }
            self.installer_outcomes.push((self.now, outcome));
        }
    }

    /// The mirror of a test that says whether an `$AB` of this run was heard.
    pub fn expect_boot_heard(&mut self, heard: bool) {
        self.boot_heard = heard;
    }

    /// Whether the last answer about the setting of `command` shows the value it asks for, and the
    /// index in `sent` of the read.
    fn shown(&self, command: InstallerCommand) -> Option<(usize, bool)> {
        let r = &self.reads;
        let flag = |test: &dyn Fn(u16) -> bool| r.flags.map(|(i, flags)| (i, test(flags)));
        match command {
            InstallerCommand::SetCurrentPersistent(a) => {
                r.currents.map(|(i, _, max)| (i, max == a))
            }
            InstallerCommand::SetHardwareMax(a) => r.currents.map(|(i, hw, _)| (i, hw == a)),
            InstallerCommand::SetCableDetection(_) | InstallerCommand::SetSafetyCheck(..) => {
                let body = installer_body(command);
                let (bit, inverted, _) = ff_letter(&body[3..4]).expect("FF letter");
                flag(&|flags| ((flags & bit != 0) != inverted) == body.ends_with('1'))
            }
            InstallerCommand::SetServiceLevel(level) => {
                let wanted = 0x0020 | u16::from(level == ServiceLevel::L2);
                flag(&|flags| flags & 0x0021 == wanted)
            }
            InstallerCommand::SetDisplayType(display) => {
                flag(&|flags| (flags & 0x0100 != 0) == (display == DisplayType::Monochrome))
            }
            InstallerCommand::SetCalibration { scale, offset_ma } => r
                .calibration
                .map(|(i, s, o)| (i, (s, o) == (scale, offset_ma))),
            InstallerCommand::ResetFaultCounters => r.counters.map(|(i, c)| (i, c == [0; 3])),
            InstallerCommand::HeartbeatAck | InstallerCommand::RestartController => None,
        }
    }

    /// The rule of the command in the slot, by the harness's own readings.
    fn installer_allowed(&self, state: u8, vflags: u16) -> bool {
        let Some(w) = &self.installer else {
            return false;
        };
        if w.command != InstallerCommand::RestartController {
            let hides_a_relay = w.body == "FF R 0" && self.relay_seen && state != 0x08;
            return !hides_a_relay && installer_may_write(&w.body, state, vflags);
        }
        // Only a `$GE` sent since the request tells.
        let flags = self.reads.flags.filter(|(index, _)| *index >= w.from);
        flags.is_some_and(|(_, flags)| {
            let checked = flags & 0x0010 == 0;
            may_restart(state, vflags, checked, self.relay_seen, self.boot_heard)
        })
    }

    /// Hand the console guard inputs to the link (the charger does it on every turn).
    pub fn set_console_limits(&mut self, limits: ConsoleLimits) {
        self.console_limits = limits;
        self.limits_handed = true;
        self.link.set_console_limits(limits);
    }

    /// Submit a typed console command (parsed, so it is an allowed one) with the design's
    /// 3000 ms send window, then exchange frames. Returns its request id, or the outcome it
    /// ended with at once.
    pub fn console(&mut self, text: &str) -> Result<u32, ConsoleOutcome> {
        let command = ConsoleCommand::parse(text.as_bytes()).expect("an allowed command");
        let r = self.console_only(command);
        self.pump();
        r
    }

    /// Submit without taking any frame.
    pub fn console_only(&mut self, command: ConsoleCommand) -> Result<u32, ConsoleOutcome> {
        self.next_console_id += 1;
        let id = self.next_console_id;
        let request = ConsoleRequest {
            id,
            command,
            send_by_ms: self.now + CONSOLE_SEND_WINDOW_MS,
        };
        if self.limits_handed {
            self.link.set_console_limits(self.console_limits);
        }
        match self.link.submit_console(self.now, request) {
            Ok(()) => Ok(id),
            Err(outcome) => {
                self.console_outcomes.push((self.now, outcome.clone()));
                Err(outcome)
            }
        }
    }

    /// The outcome of console request `id`, if it ended.
    pub fn console_outcome(&self, id: u32) -> Option<&ConsoleOutcome> {
        self.console_outcomes
            .iter()
            .map(|(_, o)| o)
            .find(|o| o.id == id)
    }

    /// Bodies of the console frames sent.
    pub fn console_bodies(&self) -> Vec<&str> {
        self.console_sent.iter().map(|s| s.body.as_str()).collect()
    }

    /// Flood mode: keep one console read pending, re-submitted as soon as one ends.
    fn flood(&mut self) {
        if !self.console_flood {
            return;
        }
        if let Some(id) = self.flood_pending {
            if self.console_outcome(id).is_none() {
                return;
            }
        }
        let read = ConsoleCommand::parse(b"$G3").expect("an allowed read");
        self.flood_pending = self.console_only(read).ok();
    }

    pub fn set_target_gen(&mut self, generation: u32, kind: TargetKind) {
        self.set_target_gen_only(generation, kind);
        self.pump();
    }

    /// Hand a current-generation target to the link without taking any frame.
    pub fn set_target_only(&mut self, kind: TargetKind) {
        let generation = self.link.snapshot().sync_generation;
        self.set_target_gen_only(generation, kind);
    }

    fn set_target_gen_only(&mut self, generation: u32, kind: TargetKind) {
        if self.link.health() == Health::Up && generation == self.link.snapshot().sync_generation {
            self.last_accepted_ms = Some(self.now);
            self.accepted_ceiling_ma = self.core_ceiling_ma;
            // `$SC` refuses < 6 A: the link reads a sub-minimum run as a pause.
            let kind = match kind {
                TargetKind::Run { current_a, .. } if current_a < 6 => TargetKind::Pause,
                kind => kind,
            };
            self.accepted = Some(Target { generation, kind });
        }
        self.link.set_target(self.now, Target { generation, kind });
    }

    fn has_core(&self) -> bool {
        self.core.is_some() || self.core_fn.is_some()
    }

    pub fn refresh_core(&mut self) {
        let kind = match self.core_fn.as_mut() {
            Some(f) => {
                let (kind, ceiling_ma) = f(&self.link, self.now);
                self.core_ceiling_ma = Some(ceiling_ma);
                Some(kind)
            }
            None => self.core,
        };
        if let Some(kind) = kind {
            self.next_core_ms = self.now + 1000;
            self.set_target(kind);
        }
    }

    /// Deliver bytes from the controller side (e.g. an `$AB` or `$AT`).
    pub fn inject(&mut self, bytes: &[u8]) {
        self.deliver(bytes);
        self.pump();
    }

    /// Deliver bytes without taking any frame afterwards (lazy scheduling, design D3).
    pub fn receive(&mut self, bytes: &[u8]) {
        self.deliver(bytes);
    }

    /// Take one frame and deliver the controller's answer, chunk by chunk. Returns false
    /// when the link had nothing to send.
    pub fn step(&mut self) -> bool {
        let Some(chunks) = self.send_one() else {
            return false;
        };
        let delay_ms = self.delay_next_reply_ms.take();
        let synced_sv = self.link.health() == Health::Up
            && self
                .last_frame
                .as_ref()
                .is_some_and(|(s, console)| !console && s.body.starts_with("SV "));
        let one_line = chunks.len() == 1 && chunks[0].iter().filter(|&&b| b == b'\r').count() == 1;
        match (self.pending_rx.as_mut(), delay_ms) {
            // The controller answers in order: a frame sent while a reply is held is
            // answered after it, with the `$AT` it causes (a stale `$AT` must not arrive
            // after a newer one).
            (Some((at, held)), delay_ms) => {
                *at = (*at).max(self.now + delay_ms.unwrap_or(0));
                held.extend(chunks);
            }
            (None, Some(delay_ms)) => self.pending_rx = Some((self.now + delay_ms, chunks)),
            (None, None) => {
                for chunk in chunks {
                    self.deliver(&chunk);
                }
                if synced_sv && one_line && self.last_answer.is_some() {
                    self.sv_quiet_answer_ms = Some(self.now);
                }
            }
        }
        true
    }

    /// Hand received bytes to the link. Only a reply with the sequence id of the last
    /// frame, a bare `$NK` (the controller could not read it) or `$AB` closes the command
    /// in flight; anything else leaves the outstanding window open until the timeout.
    /// A `$GE` answered `$OK` (from the fake or a spoofed line) is recorded for the `$FF`
    /// check, a `$GY` reply for the `$SY <i> 6` check.
    fn deliver(&mut self, bytes: &[u8]) {
        self.display.delivered(self.now, bytes);
        for &byte in bytes {
            let reply = match self.rx_mirror.push(byte).map(decode) {
                Some(Ok(Inbound::Reply(reply))) => reply,
                Some(Ok(Inbound::Event(Event::State(at)))) => {
                    self.can_disable = false;
                    self.seen_state = Some((at.state, self.now));
                    self.lock_shown = at.vflags & 0x4000 != 0;
                    self.boot_reported |= at.state == 0x00 && self.lock_shown;
                    self.pause_release
                        .state_event(at.state, at.vflags, at.current_a);
                    note_relay(&mut self.relay_seen, at.state);
                    let allowed = at.state != 0x00 && self.installer_allowed(at.state, at.vflags);
                    if let Some(w) = self.installer.as_mut() {
                        w.allowed &= allowed;
                    }
                    continue;
                }
                Some(Ok(Inbound::Event(Event::Boot(boot)))) => {
                    self.lock_shown = true;
                    self.boot_reported = false;
                    self.sb_unanswered = false;
                    self.pause_release = PauseRelease::default();
                    self.outstanding_since_ms = None;
                    self.pending_ge = None;
                    self.gy_mismatch = false;
                    self.no_fs_resend = POST_FAILURE_CODES.contains(&boot.postcode);
                    self.last_ab_postcode = Some(boot.postcode);
                    self.boot_heard = true;
                    self.relay_seen = boot.postcode == 0x08;
                    continue;
                }
                _ => continue,
            };
            let last_any = self.last_frame.as_ref();
            let last_seq = last_any.map(|(s, _)| s.seq);
            // A console reply is not the link's reading: only link frames feed the mirror.
            let last = last_any.filter(|(_, console)| !console).map(|(s, _)| s);
            // Only the first answer closes the frame: a duplicate with the same seq is
            // stale for the link (nothing in flight any more).
            let matched = self.outstanding_since_ms.is_some()
                && reply.seq.is_some_and(|s| Some(s.get()) == last_seq);
            let timeout_ms = u64::from(self.link.config().reply_timeout_ms);
            let live = matched
                && self
                    .outstanding_since_ms
                    .is_some_and(|since| self.now < since + timeout_ms);
            if live && last.is_some_and(|s| s.body == "SB") {
                self.sb_unanswered = false;
            }
            if live && last.is_some_and(|s| s.body.starts_with("SC ")) {
                let printed = reply.data.split(' ').next();
                if printed.is_some_and(|a| a.parse::<u8>().is_ok())
                    && last.is_some_and(|s| s.body.ends_with(" V"))
                {
                    self.put_back = None;
                }
            }
            let index = self.sent.len().saturating_sub(1);
            if live && reply.kind == ReplyKind::Ok {
                match last.map(|s| s.body.as_str()) {
                    Some("GS") => {
                        if let Ok(status) = rapi::typed::status(&reply.data) {
                            self.can_disable =
                                status.state == 0xFE && status.vflags & 0x4140 == 0x0100;
                            if status.state == 0xFE {
                                self.fe_not_before_ms = 0;
                            }
                            self.reads.status = Some(index);
                            self.seen_state = Some((status.state, self.now));
                            self.lock_shown = status.vflags & 0x4000 != 0;
                            self.sb_unanswered = false;
                            note_relay(&mut self.relay_seen, status.state);
                            let allowed = self.installer_allowed(status.state, status.vflags);
                            if let Some(w) = self.installer.as_mut() {
                                w.allowed = w.asked && allowed;
                            }
                        }
                    }
                    Some("GE") => {
                        if let Ok(settings) = rapi::typed::settings(&reply.data) {
                            self.reads.flags = Some((index, settings.flags));
                        }
                    }
                    Some("GC") => {
                        if let Ok(range) = rapi::typed::current_range(&reply.data) {
                            self.reads.currents = Some((index, range.hw_max_a, range.max_a));
                        }
                    }
                    Some("GA") => {
                        if let Ok(c) = rapi::typed::calibration(&reply.data) {
                            self.reads.calibration =
                                Some((index, i32::from(c.scale), i32::from(c.offset_ma)));
                        }
                    }
                    Some("GF") => {
                        if let Ok(c) = rapi::typed::fault_counters(&reply.data) {
                            let counters = [c.gfi_trips, c.no_ground_trips, c.stuck_relay_trips];
                            self.reads.counters = Some((index, counters));
                        }
                    }
                    Some("SB") if reply.data == "0" => self.lock_shown = false,
                    _ => {}
                }
            }
            let judged = last_any.filter(|(s, console)| !console || s.body.starts_with("SC "));
            if let Some((last, _)) = judged.filter(|_| live) {
                self.pause_release
                    .reply(&last.body, reply.kind, &reply.data);
            }
            if live {
                self.last_answer = Some((self.now, reply.kind, reply.data.as_str().to_string()));
                if let (Some(m), Some(last)) = (self.voltage_model.as_mut(), last) {
                    m.reply(
                        &last.body,
                        reply.kind,
                        &reply.data,
                        self.now,
                        self.ctl.last_gg_from_nova,
                    );
                }
            }
            let bare_nak = reply.seq.is_none() && reply.kind == ReplyKind::Nk;
            if bare_nak && self.outstanding_since_ms.is_some() {
                if let Some(m) = self.voltage_model.as_mut() {
                    m.bare_nak();
                }
            }
            if (live || bare_nak)
                && reply.kind == ReplyKind::Nk
                && last.is_some_and(|s| s.body == "FD")
            {
                self.fe_not_before_ms = 0;
            }
            if matched || bare_nak {
                self.outstanding_since_ms = None;
            }
            if matched && last.is_some_and(|s| s.body == "GY") {
                let interval = self.link.config().heartbeat_interval_s;
                self.gy_mismatch = reply.kind == ReplyKind::Ok
                    && rapi::typed::heartbeat(&reply.data)
                        .is_ok_and(|hb| hb.interval_s != u16::from(interval) || hb.fallback_a != 6);
            }
            match (reply.seq.map(|s| s.get()), self.pending_ge) {
                (Some(seq), Some((generation, index))) if Some(seq) == last_seq => {
                    if reply.kind == ReplyKind::Ok {
                        if let Ok(settings) = rapi::typed::settings(&reply.data) {
                            self.last_ge = Some((generation, settings.flags, index));
                        }
                    }
                    self.pending_ge = None;
                }
                // Bare `$NK`: a failed attempt, any later answer is stale.
                (None, _) => self.pending_ge = None,
                _ => {}
            }
        }
        self.vouched_at_delivery = self.vouched();
        self.link.handle_bytes(self.now, bytes);
    }

    /// Synced with a current-generation target accepted less than the TTL ago.
    fn vouched(&self) -> bool {
        let generation = self.link.snapshot().sync_generation;
        self.link.health() == Health::Up
            && self.accepted.is_some_and(|t| t.generation == generation)
            && self.target_fresh()
    }

    /// The last target handed over while it could be accepted is younger than the TTL.
    fn target_fresh(&self) -> bool {
        let ttl_ms = u64::from(self.link.config().target_ttl_ms);
        self.last_accepted_ms.is_some_and(|t| self.now < t + ttl_ms)
    }

    /// Move frames between link and controller until both are quiet, checking every frame.
    /// Events are drained after each exchange so `Logged::sent_before` is exact.
    pub fn pump(&mut self) {
        // A link that keeps the line busy without time passing is a loop (e.g. chasing a
        // clamp): fail instead of hanging.
        for _ in 0..1000 {
            if self.drain_events() {
                self.refresh_core();
            }
            self.flood();
            if !self.step() {
                // Inputs after this exchange may make a control frame due (L8 oracle).
                self.sv_quiet_answer_ms = None;
                self.drain_installer_outcome();
                // A console command ended by its guard at the pick sends nothing.
                while let Some(outcome) = self.link.take_console_outcome() {
                    self.console_outcomes.push((self.now, outcome));
                }
                // Nothing to send, and a deadline that says so: the control loop would spin.
                let next_ms = self.link.next_deadline_ms();
                assert!(
                    self.display.screen.is_none() || next_ms.is_none_or(|t| t > self.now),
                    "nothing sent at {}, due at {next_ms:?}",
                    self.now
                );
                return;
            }
        }
        panic!("more than 1000 frames at t = {} ms", self.now);
    }

    /// Take frames from the link up to the first that is not for the display. A display command has
    /// its whole exchange here: the tests of everything else do not see it.
    fn next_frame(&mut self) -> Option<Frame> {
        let mut answered_ms = None;
        loop {
            let link = &mut self.link;
            self.display.hand_over(self.now, |s| link.set_screen(s));
            let frame = self.link.poll_transmit(self.now)?;
            let console = self.link.console_sending().is_some();
            let (body, seq) = parse_frame(frame.as_bytes());
            if !self.display.frame_sent(
                self.now,
                frame.as_bytes(),
                (&body, seq),
                &self.link,
                console,
            ) {
                assert_eq!(answered_ms, None, "{body} was due before a display command");
                return Some(frame);
            }
            self.check_in_flight(&body);
            self.check_after_installer_frame(&body);
            self.outstanding_since_ms = Some(self.now);
            self.last_answer = None;
            let at_ms = self.now;
            self.last_frame = Some((Sent { at_ms, body, seq }, false));
            let chunks = self.ctl.on_frame_chunks(self.now, frame.as_bytes());
            let delay_ms = self.display.delay_next_reply_ms.take();
            match (self.pending_rx.as_mut(), delay_ms) {
                (Some((_, held)), _) => held.extend(chunks),
                (None, Some(delay_ms)) => self.pending_rx = Some((self.now + delay_ms, chunks)),
                (None, None) => {
                    for chunk in &chunks {
                        self.deliver(chunk);
                    }
                    answered_ms = self.display.is_quiet(&chunks).then_some(self.now);
                }
            }
        }
    }

    /// Take one frame from the link, check and log it, and return the controller's answer
    /// as rx chunks, not delivered yet.
    pub fn send_one(&mut self) -> Option<Vec<Vec<u8>>> {
        let frame = self.next_frame()?;
        let console = self.link.console_sending();
        {
            let (body, seq) = parse_frame(frame.as_bytes());
            if console.is_some() {
                self.check_console_frame(&body);
            } else {
                self.check_invariants(&body);
            }
            self.can_disable = false;
            if body == "FD" {
                self.own_disable = console.is_none();
                if let (None, Some(TargetKind::Run { start, .. })) =
                    (&console, self.accepted.map(|t| t.kind))
                {
                    let off_ms = match start {
                        Start::WakeAfter(SwitchOff::TenSeconds) => 10_000,
                        Start::WakeAfter(SwitchOff::ThirtySeconds) => 30_000,
                        Start::Hold | Start::Unlock | Start::Wake => 0,
                    };
                    self.fe_not_before_ms = self.now + off_ms;
                }
            }
            self.outstanding_since_ms = Some(self.now);
            self.sv_quiet_answer_ms = None;
            self.last_answer = None;
            if let Some(m) = self.voltage_model.as_mut() {
                if console.is_some() {
                    m.console_frame_sent();
                } else {
                    let synced = self.link.health() == Health::Up;
                    m.frame_sent(&body, synced, self.voltage_input_mv);
                }
            }
            if console.is_none() {
                if let Some(mv) = body.strip_prefix("SV ").and_then(|v| v.parse().ok()) {
                    self.last_sv_ms = Some(self.now);
                    self.sv_values_this_boot.push(mv);
                }
            }
            let sent = Sent {
                at_ms: self.now,
                body: body.clone(),
                seq,
            };
            self.pause_release
                .frame_sent(&sent.body, self.now, console.is_some());
            if console.is_none() && self.put_back.is_some() {
                // The frame that puts the current back, now sent: the next one is a retry.
                self.put_back = self.put_back.map(|p| PutBack { retried: true, ..p });
            }
            if console.is_none() && sets_a_current(&sent.body) {
                let read = self.link.snapshot().capacity_a;
                let maximum = sent.body.strip_prefix("SC ");
                self.put_back = Some(PutBack {
                    read_a: read.map(|c| c.value),
                    written_a: maximum.map(|n| n.parse().unwrap()),
                    retried: false,
                });
            }
            if let Some(w) = self.installer.as_mut() {
                if console.is_none() && sent.body == w.body {
                    w.written = true;
                    w.written_at = Some((self.sent.len(), self.now));
                }
                w.asked = sent.body == "GS" && console.is_none();
                w.allowed = false;
            }
            self.last_frame = Some((sent, console.is_some()));
            if let Some(c) = console {
                assert_eq!(c.seq.get(), seq, "console_sending names the frame sent");
                self.pending_ge = None;
                self.console_sent.push(ConsoleSent {
                    at_ms: self.now,
                    body,
                    seq,
                    id: c.id,
                });
            } else {
                if !matches!(body.split(' ').next(), Some("SC" | "FS")) {
                    self.resend_window = false;
                    self.no_fs_resend = false;
                }
                if body.starts_with("SC ") {
                    self.resend_cap_a = 6;
                }
                if body != "GY" && !(body.starts_with("SY ") && body.split(' ').count() == 3) {
                    self.gy_mismatch = false;
                }
                let index = self.sent.len();
                let synced = self.link.health() == Health::Up;
                if body.starts_with("FF") {
                    self.last_ff = Some(index);
                }
                self.sb_unanswered |= body == "SB";
                let kind = self.accepted.map(|t| t.kind);
                self.pause_releases +=
                    u32::from(body == "SB" && kind == Some(TargetKind::PauseUnlock));
                self.pending_ge =
                    (synced && body == "GE").then(|| (self.link.snapshot().sync_generation, index));
                if let Some(id) = self.link.console_reapplied() {
                    self.reapplied.push((index, id));
                }
                self.sent.push(Sent {
                    at_ms: self.now,
                    body,
                    seq,
                });
            }
        }
        let mut before = Vec::new();
        let name = parse_frame(frame.as_bytes()).0;
        let name = name.split(' ').next().unwrap_or_default();
        if console.is_none() && self.before_frame.is_some_and(|(n, _)| n == name) {
            let hook = self.before_frame.take().map(|(_, h)| h);
            match hook {
                Some(FrameHook::SilentReboot) => {
                    let _lost = self.ctl.reboot(self.now, self.ctl.awake_state);
                }
                Some(FrameHook::NotifiedReboot) => {
                    before = self.ctl.reboot(self.now, self.ctl.awake_state);
                }
                Some(FrameHook::ServiceLevel) => self.ctl.change_service_level(),
                Some(FrameHook::PowerOn) if !self.ctl.in_post() => self.ctl.power_on(self.now),
                Some(FrameHook::PowerOn) | None => {}
            }
        }
        self.ctl.from_console = console.is_some();
        let mut chunks = self.ctl.on_frame_chunks(self.now, frame.as_bytes());
        self.ctl.from_console = false;
        if !before.is_empty() {
            // One rx chunk: the harness judges the reboot against the link state before it.
            before.extend(chunks.concat());
            chunks = Vec::from([before]);
        }
        Some(chunks)
    }

    /// Returns true if a `Synced` event was drained.
    pub fn drain_events(&mut self) -> bool {
        while let Some(outcome) = self.link.take_console_outcome() {
            self.console_outcomes.push((self.now, outcome));
        }
        let mut synced = false;
        // `vouched_at_delivery` is judged once per chunk. An event that ends the sync
        // (a reboot, `Down`, `Unsupported`) holds for the rest of the chunk, as no frame
        // is sent while it is handled: a reboot after it is never vouched.
        let mut unvouched = false;
        while let Some(event) = self.link.poll_event() {
            if matches!(event, LinkEvent::Synced { .. }) {
                synced = true;
                self.synced_at_ms = Some(self.now);
            }
            if let Some(m) = self.voltage_model.as_mut() {
                let disabled = self.link.snapshot().voltage_check_disabled;
                m.event(&event, self.ctl.last_gg_from_nova, disabled);
            }
            if matches!(
                event,
                LinkEvent::ControllerRebooted { .. } | LinkEvent::Down
            ) {
                self.sv_values_this_boot.clear();
            }
            if matches!(
                event,
                LinkEvent::ControllerRebooted { .. } | LinkEvent::Down | LinkEvent::Unsupported
            ) {
                self.put_back = None;
            }
            match event {
                LinkEvent::ControllerRebooted { lost_notice } => {
                    self.rebooted_at_ms = Some(self.now);
                    self.resend_window = true;
                    self.boot_reported = false;
                    self.sb_unanswered = false;
                    self.pause_release = PauseRelease::default();
                    if lost_notice {
                        self.no_fs_resend = true;
                    } else if let Some(postcode) = self.last_ab_postcode {
                        // The link emits events in stream order: an `$AB` after a lost
                        // reboot reports the latest boot, POST passed or not.
                        self.no_fs_resend = POST_FAILURE_CODES.contains(&postcode);
                    }
                    self.resend_cap_a = if self.vouched_at_delivery && !unvouched {
                        u8::MAX
                    } else {
                        6
                    };
                    unvouched = true;
                }
                // While down only the `$GV` probe may be sent.
                LinkEvent::Down => {
                    self.resend_window = false;
                    unvouched = true;
                }
                LinkEvent::Unsupported => unvouched = true,
                _ => {}
            }
            self.events.push(Logged {
                at_ms: self.now,
                sent_before: self.sent.len(),
                event,
            });
        }
        // After the reboot that ends a restart.
        self.drain_installer_outcome();
        synced
    }

    /// Advance the virtual clock by `ms`, waking at every link deadline and core refresh.
    pub fn advance(&mut self, ms: u64) {
        let end = self.now + ms;
        for _ in 0..1_000_000 {
            let mut next = end;
            if let Some(d) = self.link.next_deadline_ms() {
                next = next.min(d);
            }
            if self.has_core() {
                next = next.min(self.next_core_ms);
            }
            if let Some(e) = self.ctl.next_event_ms() {
                next = next.min(e);
            }
            if let Some((at, _)) = self.pending_rx {
                next = next.min(at);
            }
            next = next.max(self.now + 1).min(end);
            self.now = next;
            self.ctl.tick(self.now);
            if let Some((_, chunks)) = self.pending_rx.take_if(|(at, _)| *at <= self.now) {
                for chunk in chunks {
                    self.deliver(&chunk);
                }
            }
            let at = self.ctl.take_wake_at();
            if !at.is_empty() {
                self.receive(&at);
            }
            self.link.handle_tick(self.now);
            self.pump();
            if self.has_core() && self.now >= self.next_core_ms {
                self.refresh_core();
            }
            if self.now >= end {
                return;
            }
        }
        panic!("advance did not reach {end}");
    }

    /// Advance in 10 ms steps until `cond` holds; panics after `max_ms`.
    pub fn advance_until(&mut self, max_ms: u64, mut cond: impl FnMut(&Harness) -> bool) {
        let end = self.now + max_ms;
        while !cond(self) {
            assert!(self.now < end, "condition not met within {max_ms} ms");
            self.advance(10);
        }
    }

    pub fn bodies(&self) -> Vec<&str> {
        self.sent.iter().map(|s| s.body.as_str()).collect()
    }

    pub fn bodies_from(&self, index: usize) -> Vec<&str> {
        self.sent[index..].iter().map(|s| s.body.as_str()).collect()
    }

    pub fn has_event(&self, event: LinkEvent) -> bool {
        self.events.iter().any(|e| e.event == event)
    }

    pub fn event_index(&self, event: LinkEvent) -> Option<usize> {
        self.events.iter().position(|e| e.event == event)
    }

    /// Safety invariants of spec `rapi-link` checked on every emitted frame, against the
    /// link state at the moment the frame was produced and the target the harness handed
    /// in (never the link's own idea of its target).
    fn check_in_flight(&self, body: &str) {
        // One command in flight: a new frame only after a matching reply, a bare `$NK`,
        // `$AB` or the timeout.
        if let Some(since) = self.outstanding_since_ms {
            assert!(
                self.now >= since + u64::from(self.link.config().reply_timeout_ms),
                "{body} at {} while the frame sent at {since} is still in flight",
                self.now
            );
        }
    }

    /// Spec "Nothing writes over the fault of a failed start": the controller may still be starting
    /// after an installer `$FR`, and would run the frame after its POST.
    fn check_read_since_restart(&self, body: &str) {
        let restart = self.installer.as_ref().filter(|w| w.body == "FR");
        if let Some((sent, _)) = restart.and_then(|w| w.written_at) {
            assert!(
                self.reads.status.is_some_and(|read| read > sent),
                "{body} at {} on a state read before the restart",
                self.now
            );
        }
    }

    /// Change `m1-debug-console` (spec "Allowed console commands", design D5): a console
    /// frame is an allowed command, sent synced, one at a time, its sets only under the
    /// guards, judged here from the harness's own mirrors where it has them.
    fn check_console_frame(&self, body: &str) {
        self.check_in_flight(body);
        self.check_after_installer_frame(body);
        let link = &self.link;
        let tokens: Vec<&str> = body.split(' ').collect();
        assert_eq!(link.health(), Health::Up, "console {body} while not synced");
        let limits = self.console_limits;
        let generation = link.snapshot().sync_generation;
        let current_gen = self.accepted.filter(|t| t.generation == generation);
        let set_guards = || {
            assert!(!limits.reset_latch, "console {body} under the reset latch");
            assert!(
                current_gen.is_some() && self.target_fresh(),
                "console {body} with a stale target at {}",
                self.now
            );
        };
        let state = link.snapshot().state.map(|s| s.value);
        let seen = self.seen_state.map(|(s, _)| s);
        let in_fault = [state, seen]
            .into_iter()
            .flatten()
            .any(|s| matches!(s, 0x04..=0x11));
        let run_state = || {
            set_guards();
            self.check_read_since_restart(body);
            assert!(
                !in_fault,
                "console {body} in a fault state {state:?}/{seen:?}"
            );
            if let Some(prev) = self.console_sent[self.console_floor..]
                .iter()
                .rev()
                .find(|c| matches!(c.body.as_str(), "FS" | "FE" | "FD" | "FR"))
            {
                assert!(
                    self.now >= prev.at_ms + 60_000,
                    "console {body} at {} after {} at {}",
                    self.now,
                    prev.body,
                    prev.at_ms
                );
            }
        };
        if let Some(prev) = self.console_sent[self.console_floor..].last() {
            assert!(
                self.now >= prev.at_ms + 1000,
                "console {body} at {} after a console frame at {}",
                self.now,
                prev.at_ms
            );
        }
        match tokens.as_slice() {
            [read] if read.len() == 2 && read.starts_with('G') => {
                assert!("0345ACDEFGHIMOPRSTUVYZ".contains(&read[1..]), "read {body}");
            }
            ["SC", n, "V"] => {
                set_guards();
                let n: u32 = n.parse().expect("SC amps");
                assert!(
                    n * 1000 <= limits.ceiling_ma,
                    "console {body} above the installer maximum {} mA",
                    limits.ceiling_ma
                );
                // Ground truth (design D5, D6 R2): under a target other than run, only to a
                // controller sleeping or disabled (not 0x00, the 250 ms way out of sleep
                // that ends with the relay closed). Residual of the design: a local wake
                // after the controller answered the `$GS` the guard judged.
                let run_target =
                    matches!(current_gen.map(|t| t.kind), Some(TargetKind::Run { .. }));
                let last_gs = self.sent.iter().rev().find(|s| s.body == "GS");
                let woke_after_reading = self
                    .ctl
                    .transitions
                    .iter()
                    .rev()
                    .find(|t| matches!(t.from, 0xFE | 0xFF))
                    .is_some_and(|t| {
                        matches!(t.cause, Cause::Own | Cause::Button | Cause::DelayTimer)
                            && last_gs.is_some_and(|gs| t.at_ms >= gs.at_ms)
                    });
                // Round 5 decision 2: and never above the effective cap handed in.
                assert!(
                    run_target || !self.limits_handed || n * 1000 <= limits.permitted_ma,
                    "console {body} under {current_gen:?} above the cap {} mA",
                    limits.permitted_ma
                );
                assert!(
                    run_target || woke_after_reading || matches!(self.ctl.state, 0xFE | 0xFF),
                    "console {body} at {} in state {:#04x} under {current_gen:?}",
                    self.now,
                    self.ctl.state
                );
            }
            ["FS"] => run_state(),
            ["FE"] => {
                run_state();
                assert!(
                    self.now >= limits.enable_not_before_ms,
                    "console FE in the off time"
                );
                let capacity = link.snapshot().capacity_a.expect("a capacity reading");
                assert!(
                    self.now <= capacity.observed_at_ms + 5000
                        && u32::from(capacity.value) * 1000 <= limits.permitted_ma,
                    "console FE at {} with capacity {capacity:?}, cap {} mA",
                    self.now,
                    limits.permitted_ma
                );
            }
            ["FD"] | ["FR"] => {
                run_state();
                for s in [state, seen].into_iter().flatten() {
                    assert!(s != 0x03, "console {body} while charging");
                }
            }
            ["FP", _, _, ..] | ["FB", _] => {}
            _ => panic!("console frame {body} is not an allowed command"),
        }
    }

    /// Change `m2-grid-voltage` (L1, L2, L6, L7): a `$SV` value in range and never a
    /// controller default; while synced, 30000 ms after the previous `$SV` of this Nova run
    /// and the next frame after a `$GG` reply showing a value Nova sent in this controller
    /// boot.
    fn check_voltage_frame(&self, body: &str, up: bool) {
        let mv: u32 = body
            .strip_prefix("SV ")
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("SV form: {body}"));
        assert!(
            (MIN_VOLTAGE_MV..=MAX_VOLTAGE_MV).contains(&mv),
            "{body} out of range"
        );
        assert!(
            !voltage::CONTROLLER_DEFAULTS_MV.contains(&mv),
            "{body} at a controller default"
        );
        if !up {
            return;
        }
        let last = self.last_sv_ms.expect("a resync SV before a synced one");
        assert!(
            self.now >= last + 30_000,
            "{body} at {} after a SV at {last}",
            self.now
        );
        let after_gg = self
            .last_frame
            .as_ref()
            .is_some_and(|(s, console)| !console && s.body == "GG");
        assert!(
            after_gg,
            "{body} not right after a GG: {:?}",
            self.last_frame
        );
        let shown = match &self.last_answer {
            Some((at_ms, ReplyKind::Ok, data)) => {
                // Within the window after the reply: no stalled turn in between.
                assert!(
                    self.now <= at_ms + SV_WINDOW_MS,
                    "{body} at {}, the GG reply at {at_ms}",
                    self.now
                );
                data.split(' ').nth(1).and_then(|v| v.parse().ok())
            }
            _ => None,
        };
        assert!(
            shown.is_some_and(|v: u32| self.sv_values_this_boot.contains(&v)),
            "{body} after a GG reply {:?}, values sent {:?}",
            self.last_answer,
            self.sv_values_this_boot
        );
    }

    /// Change `m2-session-limits`, "The current is set again right before a start": the frame
    /// before `$SB` or `$FE` is a `$SC` of the link with the current of `target` (under a pause, its
    /// cap at most), answered with the current in force, and nothing was sent since. The `$SB` that
    /// passed this check may stand between it and `$FE`.
    fn check_start_current(&self, body: &str, target: Option<TargetKind>) {
        let last = self.last_frame.as_ref().filter(|(_, console)| !console);
        let after_release = body == "FE" && last.is_some_and(|(s, _)| s.body == "SB");
        let current = if after_release {
            self.sent.iter().nth_back(1)
        } else {
            last.map(|(s, _)| s)
        };
        let asked_a = current
            .and_then(|s| {
                s.body
                    .strip_prefix("SC ")?
                    .strip_suffix(" V")?
                    .parse::<u8>()
                    .ok()
            })
            .map(u32::from);
        let asked = match target {
            Some(TargetKind::Run { current_a, .. }) => asked_a == Some(u32::from(current_a)),
            _ => asked_a.is_some_and(|a| a <= (self.console_limits.permitted_ma / 1000).max(6)),
        };
        // The same window as for a synced `$SV`.
        let answered = self.last_answer.as_ref().is_some_and(|(at, kind, data)| {
            let printed = data
                .split(' ')
                .next()
                .is_some_and(|a| a.parse::<u8>().is_ok());
            self.now <= at + SV_WINDOW_MS && (*kind == ReplyKind::Ok || printed)
        });
        assert!(
            asked && answered,
            "{body} at {} for {target:?} after {:?}, answered {:?}",
            self.now,
            self.last_frame,
            self.last_answer
        );
    }

    /// Change `m3-cable-current-detection`: an installer frame leaves for the command in the slot,
    /// once, in time, right after the answer to a `$GS` sent for it that allows it.
    fn check_installer_frame(&self, body: &str) {
        let w = self.installer.as_ref();
        let w = w.unwrap_or_else(|| panic!("{body} without an installer command"));
        assert_eq!(self.link.health(), Health::Up, "{body} while not synced");
        assert_eq!(body, w.body, "not the command submitted");
        assert!(!w.written, "{body} written twice");
        assert!(
            self.now < w.submitted_at_ms + INSTALLER_SEND_WINDOW_MS
                && self.now < w.grant_expires_ms,
            "{body} at {} for {w:?}",
            self.now
        );
        let limits = self.console_limits;
        assert!(
            !limits.reset_latch && !limits.update_hold,
            "{body} while the charger is held"
        );
        let answered = self.last_answer.as_ref().map(|(at, _, _)| *at);
        assert!(
            w.allowed && answered.is_some_and(|at| self.now <= at + SV_WINDOW_MS),
            "{body} at {} not on a reading that allows it: {w:?}, answered {answered:?}",
            self.now
        );
    }

    /// The resync starts right after an installer frame: nothing goes between, except the current
    /// that is put back (see [`Harness::check_put_back`]) and the re-send of a controller seen
    /// rebooting. The restart starts none.
    fn check_after_installer_frame(&self, body: &str) {
        let after = self.last_frame.as_ref().is_some_and(|(s, console)| {
            !console && is_installer_body(&s.body) && s.body != "FR" && !sets_a_current(&s.body)
        });
        assert!(
            !after || body == "GV" || self.resend_window,
            "{body} right after an installer frame"
        );
        assert!(
            self.put_back.is_none() || body.starts_with("SC "),
            "{body} before the current was put back"
        );
    }

    /// Change `m3-controller-installer-tools`, D2: right after a write that changes the current, and
    /// until an answer gives the current in force.
    fn check_put_back(&self, body: &str, put_back: PutBack) {
        let current = body.strip_prefix("SC ").and_then(|b| b.strip_suffix(" V"));
        let n: u8 = current.and_then(|n| n.parse().ok()).expect("SC <x> V");
        let cap_a = (self.console_limits.permitted_ma / 1000).max(6);
        assert!(
            !self.limits_handed || u32::from(n) <= cap_a,
            "{body} put back above the {cap_a} A cap"
        );
        let target_a = match self.accepted.map(|t| t.kind) {
            _ if !self.target_fresh() => 6,
            Some(TargetKind::Run { current_a, .. }) => current_a,
            Some(_) if self.limits_handed => u8::MAX,
            _ => 6,
        };
        let read_a = put_back.read_a.unwrap_or(6);
        let bounds = [target_a, read_a, put_back.written_a.unwrap_or(u8::MAX)];
        let highest = bounds.into_iter().min().unwrap().max(6);
        assert!(
            (6..=highest).contains(&n),
            "{body} put back, not within {bounds:?}"
        );
        assert!(
            !put_back.retried || n == 6,
            "{body} put back after a failure"
        );
    }

    fn check_invariants(&self, body: &str) {
        self.check_after_installer_frame(body);
        let tokens: Vec<&str> = body.split(' ').collect();
        let link = &self.link;
        self.check_in_flight(body);
        if let Some(put_back) = self.put_back {
            return self.check_put_back(body, put_back);
        }
        if is_installer_body(body) {
            return self.check_installer_frame(body);
        }
        let health = link.health();
        let up = health == Health::Up;
        let generation = link.snapshot().sync_generation;
        let target = self.accepted;
        let current_gen = target.filter(|t| t.generation == generation);
        let fresh = self.target_fresh();
        let interval = link.config().heartbeat_interval_s.to_string();
        let state = link.snapshot().state.map(|s| s.value);
        let in_fault = state.is_some_and(|s| matches!(s, 0x04..=0x11));
        let seen = self.seen_state.map(|(s, _)| s);
        let name = tokens[0];
        if up && name == "FS" {
            self.check_read_since_restart(body);
        }
        if matches!(name, "FS" | "FE") {
            // `$FS` turns a fault (a POST failure included) into sleeping: a fault clear.
            assert!(
                !in_fault,
                "{body} while the controller is in fault {state:?}"
            );
            assert!(
                up || !self.no_fs_resend,
                "{body} re-sent after a POST-failure $AB or a lost reboot"
            );
            if up {
                // Spec "Run state reconciliation" (change `m1-charge-control`): nothing to a
                // disabled (0xFF) or faulted controller, judged on the delivered bytes too.
                for s in [state, seen].into_iter().flatten() {
                    assert!(
                        (s != 0xFF || self.own_disable) && !matches!(s, 0x04..=0x11),
                        "{body} to a controller in state {s:#04x}"
                    );
                }
            }
        }
        assert!(
            name != "FE" || self.now >= self.fe_not_before_ms,
            "FE at {}, during the switch-off that lasts until {}",
            self.now,
            self.fe_not_before_ms
        );
        assert!(!matches!(name, "Z0" | "SK"), "forbidden frame {body}");
        // L8 (change `m2-grid-voltage`): the frame right after a synced `$SV` answered at
        // once, at the same instant, was due when the `$SV` was taken.
        assert!(
            !(self.sv_quiet_answer_ms == Some(self.now)
                && matches!(name, "SC" | "FS" | "FE" | "SY" | "SB")),
            "{body} at {} was due when the SV before it was taken",
            self.now
        );
        match name {
            "FD" => {
                assert!(up && fresh);
                assert!(matches!(
                    current_gen.map(|t| t.kind),
                    Some(TargetKind::Run {
                        start: Start::WakeAfter(_),
                        ..
                    })
                ));
                assert!(self.can_disable, "FD without a safe GS");
                let (last, console) = self.last_frame.as_ref().unwrap();
                assert!(!*console && last.body == "GS" && self.now - last.at_ms <= 100);
                let (at_ms, kind, _) = self.last_answer.as_ref().unwrap();
                assert!(*kind == ReplyKind::Ok && self.now - *at_ms <= 50);
            }
            "SV" => self.check_voltage_frame(body, up),
            "FF" => {
                assert_eq!(tokens.len(), 3, "FF form: {body}");
                let (bit, inverted, _) = ff_letter(tokens[1]).expect("FF letter");
                let enabled = match tokens[2] {
                    "1" => true,
                    "0" => false,
                    _ => panic!("FF value: {body}"),
                };
                assert!(up, "{body} while not synced");
                // EEPROM write only on a real change seen by a `$GE` of this generation,
                // read after the previous `$FF` (no blind retry).
                let (ge_gen, flags, ge_index) = self.last_ge.expect("FF without a GE read");
                assert_eq!(
                    ge_gen, generation,
                    "{body} after a GE of another generation"
                );
                assert!(
                    self.last_ff.is_none_or(|ff| ge_index > ff),
                    "{body} without a GE read since the previous FF"
                );
                let shown = (flags & bit != 0) != inverted;
                assert_ne!(shown, enabled, "{body} for a feature already in that state");
            }
            "SY" => match tokens.len() {
                1 => {
                    assert!(up, "pulse while not synced");
                    assert!(current_gen.is_some(), "pulse without current target");
                    assert!(fresh, "pulse with a stale target at {}", self.now);
                }
                3 => {
                    assert_eq!(tokens[1], interval, "SY interval: {body}");
                    assert_eq!(tokens[2], "6", "SY fallback: {body}");
                    // `$SY <i> 6` resets the controller timer like a pulse (design D7).
                    if up {
                        assert!(
                            current_gen.is_some() && fresh,
                            "{body} while synced without a fresh current target"
                        );
                    } else {
                        assert!(
                            self.gy_mismatch,
                            "{body} in resync without a GY configuration mismatch"
                        );
                    }
                }
                _ => panic!("forbidden SY form: {body}"),
            },
            "SC" => {
                assert!(
                    tokens.len() == 3 && tokens[2] == "V",
                    "non-volatile SC: {body}"
                );
                let n: u8 = tokens[1].parse().unwrap();
                let run_a = match target.map(|t| t.kind) {
                    Some(TargetKind::Run { current_a, .. }) => Some(current_a),
                    _ => None,
                };
                if up && current_gen.is_none() {
                    // Synced without any target of this generation for the target TTL,
                    // counted from the sync: the comms-loss correction (design D7).
                    let ttl_ms = u64::from(link.config().target_ttl_ms);
                    let synced_at = self.synced_at_ms.expect("synced");
                    assert_eq!(n, 6, "{body} without a current-generation target");
                    assert!(
                        self.now >= synced_at + ttl_ms,
                        "{body} at {} without a target, synced at {synced_at}",
                        self.now
                    );
                } else if up && run_a.is_none() && current_gen.is_some() {
                    // A pause keeps the controller's current: Nova lowers it to the
                    // effective cap handed in (6 A at least), never more, and only to a
                    // controller not known at or below it (`m1-rapi-link-and-constraints`
                    // D3).
                    assert!(self.limits_handed, "{body} under {target:?} without a cap");
                    let cap_a = (self.console_limits.permitted_ma / 1000).max(6);
                    assert!(
                        u32::from(n) <= cap_a,
                        "{body} under a pause above the {cap_a} A cap"
                    );
                    if !fresh {
                        assert!(n <= 6, "{body} under a stale pause");
                    }
                } else if up {
                    if let Some(ceiling_ma) = self.core_ceiling_ma {
                        assert!(
                            u32::from(n) * 1000 <= ceiling_ma,
                            "{body} above the core ceiling {ceiling_ma} mA"
                        );
                    }
                    assert!(current_gen.is_some(), "{body} from another generation");
                    let current_a = run_a.unwrap_or_else(|| panic!("{body} with {target:?}"));
                    assert!(n <= current_a, "{body} above target {current_a}");
                    if !fresh {
                        // A stale target never raises the current: the controller may be
                        // at its 6 A heartbeat fallback by the time any `$SC` lands, so
                        // the comms-loss value is the bound, whatever the link observed.
                        assert!(
                            n <= 6,
                            "{body} with a stale target at {}, controller at {} A",
                            self.now,
                            self.ctl.capacity_a
                        );
                    }
                } else {
                    assert!(self.resend_window, "{body} while not synced, not a re-send");
                    // Spec "Run current re-sent after a reboot is bounded".
                    let cap_a = (self.console_limits.permitted_ma / 1000).max(6);
                    assert!(
                        !self.limits_handed || u32::from(n) <= cap_a,
                        "{body} re-sent above the {cap_a} A cap"
                    );
                    match run_a {
                        Some(current_a) => {
                            assert!(n <= current_a, "{body} above target {current_a}");
                            if let Some(ceiling_ma) = self.accepted_ceiling_ma {
                                assert!(
                                    u32::from(n) * 1000 <= ceiling_ma,
                                    "{body} above the core ceiling {ceiling_ma} mA"
                                );
                            }
                            // Re-send after a reboot detected while not synced or with a
                            // stale target: the comms-loss value at most (design D8).
                            assert!(
                                n <= self.resend_cap_a,
                                "{body} re-sent above {} A",
                                self.resend_cap_a
                            );
                        }
                        // No run target (none yet, or a pause `$FS` cannot apply): the
                        // comms-loss value only.
                        None => assert!(n <= 6, "{body} re-sent with {target:?}"),
                    }
                }
            }
            "FS" => {
                assert!(
                    matches!(
                        target.map(|t| t.kind),
                        Some(TargetKind::Pause | TargetKind::PauseUnlock)
                    ) || (self.own_disable && seen == Some(0xFF)),
                    "FS: {target:?}"
                );
                if up {
                    assert!(current_gen.is_some(), "FS from another generation");
                    // Spec "Pause only on a current state reading": younger than the `$GS`
                    // period plus the reply timeout.
                    let cfg = link.config();
                    let max_age_ms =
                        u64::from(cfg.polls.status_ms) + u64::from(cfg.reply_timeout_ms);
                    let (_, seen_at) = self.seen_state.expect("FS without any state reading");
                    assert!(
                        self.now < seen_at + max_age_ms,
                        "FS at {} on a state reading from {seen_at}",
                        self.now
                    );
                } else {
                    assert!(self.resend_window, "FS while not synced, not a re-send");
                }
            }
            // Change `m1-charge-control` (design D4): the link never resumes on its own.
            // `$FE` only for a fresh current-generation run target marked wake, after the
            // boot lock was released; `$SB` never for a held run target, and for a pause only
            // when it asks for it (change `m2-session-limits`, design D4b).
            "FE" | "SB" => {
                assert!(up, "{body} while not synced");
                assert!(fresh, "{body} with a stale target at {}", self.now);
                let start = match current_gen.map(|t| t.kind) {
                    Some(TargetKind::Run { start, .. }) => Some(start),
                    Some(TargetKind::PauseUnlock) if name == "SB" => None,
                    _ => panic!("{body} with target {target:?}"),
                };
                self.check_start_current(body, target.map(|t| t.kind));
                if name == "FE" {
                    assert!(
                        matches!(start, Some(Start::Wake | Start::WakeAfter(_))),
                        "FE with target {target:?}"
                    );
                    assert!(!self.lock_shown, "FE before the boot lock was released");
                } else {
                    assert_ne!(start, Some(Start::Hold), "SB with target {target:?}");
                    if start.is_none() {
                        assert!(self.limits_handed, "{body} under a pause without a cap");
                        let cap_a = (self.console_limits.permitted_ma / 1000).max(6);
                        self.pause_release
                            .check(self.now, u8::try_from(cap_a).unwrap_or(u8::MAX));
                        // Accepted (D4b, "Left over"): a reset in the last second.
                        assert!(
                            self.ctl.reset_at().is_none_or(|at| self.now <= at + 1000),
                            "SB under a pause at {}, in the serial port since the reset",
                            self.now
                        );
                    }
                    assert!(
                        !self.boot_reported,
                        "SB between a boot report ($AT 00) and its reboot handling"
                    );
                    // Ground truth: a `$SB` the controller buffers while it boots runs
                    // right after `$AB`, before the post-boot re-send and resync. After a
                    // delivered `$AT 00` the check above rules it out. Before it (serial
                    // port open about 1.5 s earlier) Nova cannot see the reset, so only a
                    // retry is ruled out: after a failed `$SB`, a `$GS` must be answered
                    // first, which a rebooting controller does only after its `$AT 00`.
                    if self.ctl.in_post() {
                        assert!(
                            !self.sb_unanswered,
                            "SB retried at {} without a GS answered since",
                            self.now
                        );
                    }
                }
            }
            _ => {}
        }
    }
}
