//! Charger + fake controller + virtual clock (change `m1-charge-control`, groups 3–5).
//!
//! The fake controller of the `rapi` link tests (included by `#[path]` from each test
//! file as `link_support`) answers the frames the [`Charger`] emits. Every frame is checked
//! against oracles built from the fake controller's ground truth (its `transitions` and
//! who caused them) and from the commands the harness accepted, never from the core's own
//! latches:
//! - `$SC n V`: n × 1000 ≤ the ground-truth bound: the installer maximum, the user limit
//!   the harness handed in (accepted commands, restored settings; a running temporary
//!   limit replaces the permanent one until its end, design D7), the controller maximum and
//!   the PP rating of the fake. When that bound is below 6000 mA Nova must pause: the only
//!   `$SC` allowed is the 6 A comms-loss re-send after a controller reboot, while the link
//!   is not synced;
//! - `$FE`, and a `$SB` that ends the pause: never while mode Off; never within 60000 ms of Nova's start, of the last
//!   active → 0xFE transition caused by Nova's `$FS`, or of a reboot from 0x02/0x03 (design
//!   D11 as amended; local stops start the window only once observed, which the scenario
//!   tests cover); never during a user pause. A `$SB` that wakes nothing is judged by [`unlock`];
//! - a user pause (change `m4-unlock-every-pause`, I1) is an accepted `Pause`, a button `Paused`,
//!   or a sleep that no `$FS` of Nova explains: one that somebody else caused, one found at the
//!   first reading of a Nova run without a valid hand-over, and one still read after an answered
//!   `$FE`. It ends with a decision made after it (`Resume`, a press, a badge, a Boost, Off left,
//!   mode Solar or Scheduled chosen) or with a local wake it yields to (button, or the
//!   controller's own wake when the button is neither owned nor known to be absent; never a
//!   boot, D5). A closed gate cancels a resume but brings no user pause back (D2);
//! - no `$FD`, `$FC`, `$Z0`, and event sequence numbers strictly +1, a gap being exactly
//!   the events counted as dropped since the last drain.
//!
//! Change `m2-ota-not-while-charging` (task 1.4): while the firmware update hold the harness
//! handed in is in force (a number given, less than `HOLD_MAX_MS` since the harness first
//! gave it), no `$FE` or `$SB` of Nova's and no console `$FE`, `$FD` or `$FR` is written. A
//! restart may carry the hand-over hint: the sleep the new run first reads is then
//! Nova's own pause only if that reading comes with the link up, within `HANDOVER_MAX_MS` of
//! the hint's creation, with no controller reboot since the restart and with the boot lock
//! released (change `m2-pause-across-restart` D2); otherwise it is a user pause, whoever
//! caused it. The pause is never offered any more when a `$FE` or `$SB` is taken.
//!
//! Change `m2-load-shedding` (task 3.10): with [`ChargerHarness::grid`] set, every wake of the
//! clock is a control turn of core 1, which hands over the shedding settings and the grid
//! readings first. No `$FE` or `$SB` of Nova's is written while the load shedding cap is under
//! 6000 mA (INV18).
//!
//! A `$SC` obeys that cap too, as of the turn that sends it, the one re-sent after a controller
//! reboot included (change `resend-within-permitted-current`). A rebooted controller is at its stored
//! maximum: once Nova has learned of the reboot, every cap is applied before the harness is quiet
//! again. A frame without an answer, the re-send or one of the resync, delays that by the time the
//! link waits before its next frame; so does another reboot, until Nova learns of it. A `$SC` refused
//! without a value (`$NK :SS`) would delay it too, up to 1 s after the `$FS`: the harness does not
//! allow for that, so no test may refuse one at a reboot.
//!
//! Change `m2-solar-divert` (group 3): the solar settings come with the grid readings, and the solar
//! cap bounds the frames like the load shedding cap. While it alone closes the gate, a resume is
//! accepted, and the pause is Nova's.
//!
//! Change `m2-session-limits` (group 1): the oracle of the session limit is in [`limit`]. While the
//! limit is reached, no `$FE` of Nova's is written, nor a `$SB` that ends the pause (INV2). Whoever wakes, the current set in the controller at that moment is
//! within every cap, a reset that Nova could not see included (D4c). A restart takes the stored limit
//! and meter of [`flash`].
//!
//! Change `m2-schedule-boost` (group 3): the schedule comes with the grid readings, and [`decision`]
//! judges who decides. A wait for the schedule is a wait like the one for the sun.
//!
//! Change `m3-vehicle-data` (group 1): the values of the car come with the grid readings. [`vehicle`]
//! says from the messages when each is available and when the car got to the target of a limit;
//! [`limit`] follows a limit by one of them, and judges the answer to each of those commands.
//!
//! Change `m4-rfid` (group 2): [`badge`] says who has a permission. Access is free, as without a badge
//! record, until a test says otherwise. A badge start is a resume decision for every oracle.
//!
//! Change `m5-manual-start` (group 1): [`manual`] says who gave a start. The option is off until a test
//! says otherwise. A manual start is a resume decision for every oracle. A run that begins after a dip
//! of the supply takes its first sleep as Nova's by a rule of its own ([`ChargerHarness::hint`]).
//!
//! Change `m1-debug-console` (task 2.5): debug-console frames are recorded apart
//! (`console_sent`), not in `sent`, and the state changes they cause are
//! [`Cause::Console`], so a sleep by a console `$FS` is a user pause in the oracles. They are
//! checked for their shape and the installer maximum only; the guards are the link tests'.
#![allow(dead_code)]

pub mod badge;
pub mod crash;
pub mod day;
pub mod decision;
pub mod flash;
pub mod house;
pub mod limit;
pub mod manual;
pub mod unlock;
pub mod vehicle;
pub mod week;

use crate::link_support::display::DisplayWatch;
use crate::link_support::{is_installer_body, parse_frame, Cause, FakeController, FrontButton};
use evse_core::charger::{
    ButtonAction, ChargeStatus, Charger, ChargerConfig, Command, Event, EventKind, Mode,
    PauseCause, Rejected, RfidPolicy, StartHint, UserSettings, HANDOVER_MAX_MS, HOLD_MAX_MS,
    MIN_LIMIT_MA, MIN_OFF_MS, PLAUSIBLE_UNIX_S, TEMPORARY_MAX_S,
};
use evse_core::constraints::{CapSource, ControllerTarget, Gate, Gates};
use evse_core::measurement::{Quantity, RawReading};
use evse_core::schedule::Schedule;
use evse_core::shedding::Settings;
use evse_core::solar;
use rapi::link::{
    ConsoleOutcome, ConsoleRequest, Health, Observed, RunCommand, RunOp, RunOutcome, Start,
    TargetKind, CONSOLE_SEND_WINDOW_MS,
};
use rapi::{ConsoleCommand, Frame};
use std::collections::VecDeque;

pub const INSTALLER_MAX_MA: u32 = 32_000;
/// A charge that must stop does within this time on a good line: one period of the state readings, for a
/// wake that nothing announced, and the `$FS`.
const STOP_MS: u64 = 6_000;
/// How much too short a minimum off time may be: seen 1 ms short once (2027-01-01, "SB at 93000 within
/// the minimum off time from 63001"), in none of 1.4 million other sequences. Of no effect on 30 s.
const OFF_TOLERANCE_MS: u64 = 10;
/// The harness clock never reaches `u64::MAX`: there every saturated deadline is due at
/// once and frames never stop (design D13), which no firmware clock reaches.
pub const CLOCK_END_MS: u64 = u64::MAX - 1;
/// `$GE` flag of a disabled controller button (`$FF B 0`).
const GE_BUTTON_DISABLED: u16 = 0x8000;

/// Ground truth of a temporary limit as handed in (design D7): `until_ms` is fixed from
/// the command, or from the first plausible wall clock after a restore.
#[derive(Clone, Copy, Debug)]
pub struct TemporaryTruth {
    pub limit_ma: u32,
    pub set_at_unix_s: u64,
    pub until_unix_s: u64,
    pub until_ms: Option<u64>,
}

/// A restored temporary limit: end unknown until a plausible clock; a raising one is dropped
/// (design D7).
fn restored_temporary(settings: UserSettings) -> Option<TemporaryTruth> {
    settings
        .temporary
        .filter(|t| t.limit_ma <= settings.permanent_ma)
        .map(|t| TemporaryTruth {
            limit_ma: t.limit_ma,
            set_at_unix_s: t.set_at_unix_s,
            until_unix_s: t.until_unix_s,
            until_ms: None,
        })
}

/// What a run exercised (proptest coverage counters).
#[derive(Clone, Copy, Debug, Default)]
pub struct Coverage {
    pub fe: bool,
    pub sb: bool,
    /// `$FE` ending a sleep that Nova could not explain, after a decision.
    pub fe_after_unexplained: bool,
    pub events_dropped: bool,
    pub temporary_active: bool,
    /// The charger closed the gate "firmware update" (change `m2-ota-not-while-charging`).
    pub update_gate: bool,
    /// A first sleeping reading taken as Nova's pause under the hand-over hint.
    pub handover_applied: bool,
    /// A first sleeping reading under the hint taken as a user pause.
    pub handover_refused: bool,
    /// `$FE` after a hand-over applied.
    pub fe_after_handover: bool,
    /// Nova's `$FS` opened a relay whose closure it had not read: its last reading was the
    /// 0x00 of the wake (change `m2-pause-across-restart`, P9).
    pub fs_after_unseen_closure: bool,
    /// `$FE` in mode Solar, and one that ends a sleep that Nova could not explain.
    pub fe_solar: bool,
    pub fe_solar_after_unexplained: bool,
    /// A local stop in the resync after a cut, unchanged for Nova (0xFE known), that must hold;
    /// and one that the oracle leaves to Nova, its `$FS` unsettled.
    pub stop_in_resync: bool,
    pub stop_in_resync_left_out: bool,
    /// One that Nova takes for a vehicle plugged in.
    pub plug_in_resync: bool,
}

/// One of Nova's run frames (`$FS`, `$FE`) as sent. `sent_idx` (its index in `sent`) and
/// `transitions_before` (the fake's transition count when it was sent) order it against
/// the controller's transitions and Nova's readings, within one ms too.
#[derive(Clone, Copy, Debug)]
pub struct RunFrame {
    pub sent_idx: usize,
    pub transitions_before: usize,
    pub fs: bool,
    /// Lost on a cut line.
    pub lost: bool,
    /// Got a final answer (`$OK` or `$NK` with its id).
    pub answered: bool,
    /// Nova read a state after that answer.
    pub outcome_read: bool,
}

/// A sleep that Nova cannot explain, as ground truth.
#[derive(Clone, Copy, Debug)]
struct Unexplained {
    since_ms: u64,
    /// Somebody made a decision after it.
    decided: bool,
}

/// A reading that shows an unexplained sleep whoever caused it: the first one of a run, or the one
/// after an answered `$FE`. Transitions and decisions before it.
#[derive(Clone, Copy, Debug)]
struct SleepFound {
    at_ms: u64,
    transitions: usize,
    resumes: usize,
}

/// An active state (0x01-0x03) carried back to Nova on a live line (`$GS` reply or `$AT`),
/// ordered like [`RunFrame`]: the index in `sent` of the frame whose answer carried it (of the next
/// frame, for an `$AT` that answers none) and the fake's transition count after that exchange, or
/// before the sleep reported in the same chunk.
#[derive(Clone, Copy, Debug)]
pub struct ActiveRead {
    pub sent_idx: usize,
    pub transitions_after: usize,
}

#[derive(Clone, Debug)]
pub struct Sent {
    pub at_ms: u64,
    pub body: String,
}

/// An `$AT` with an active state comes before the last `$AT fe` of `bytes`.
fn wake_then_sleep(bytes: &[u8]) -> bool {
    let sleep = bytes.windows(7).rposition(|w| w == b"$AT fe ");
    sleep.is_some_and(|end| {
        bytes[..end]
            .windows(7)
            .any(|w| matches!(w, b"$AT 01 " | b"$AT 02 " | b"$AT 03 "))
    })
}

/// The default of the overrun delay.
pub const OVERRUN_DELAY_S: u8 = 15;

/// What core 1 hands over at each control turn: the shedding settings and the MQTT cells.
#[derive(Clone, Debug)]
pub struct Grid {
    pub settings: Settings,
    pub solar: solar::Settings,
    pub rev: u32,
    pub configured: u16,
    pub readings: [Option<RawReading>; Quantity::COUNT],
    pub overrun_delay_s: u8,
}

impl Grid {
    /// Every topic configured, no reading yet.
    pub fn new(settings: Settings) -> Grid {
        Grid {
            settings,
            solar: solar::Settings::DEFAULT,
            rev: 1,
            configured: 0b11_1111,
            readings: [None; Quantity::COUNT],
            overrun_delay_s: OVERRUN_DELAY_S,
        }
    }
}

type Hint = Option<(StartHint, u64)>;

pub struct ChargerHarness {
    pub ch: Charger,
    pub ctl: FakeController,
    pub now: u64,
    pub sent: Vec<Sent>,
    pub events: Vec<Event>,
    /// Oracle mirror of the persisted mode, from accepted commands.
    pub mode_off: bool,
    /// A test submitted an installer command, with a grant: its frame may go (the tests of `rapi`
    /// judge it).
    pub installer_writes: bool,
    /// Times of the decisions that end a user pause: accepted `Resume` and Boost, button
    /// `Resumed`, badge start, Off left, mode Solar or Scheduled chosen. Never a Normal → Normal.
    pub resumes: Vec<u64>,
    sleep_found: Option<SleepFound>,
    /// Sleeps (index in the fake's transitions) reported in a link cut while Nova knew the
    /// controller asleep and no press could act: Nova takes the report for a vehicle plugged in or
    /// out (change `m4-unlock-every-pause`, D1).
    taken_for_a_plug: Vec<usize>,
    /// Nova (re)start time: the minimum off time also runs from it (D11 amendment B).
    pub nova_start_ms: u64,
    /// The fake's state when the current Nova run first read a state. Taken from
    /// the fake, at the time the link first holds a state reading: a change before that
    /// (e.g. a reboot while the line was cut from Nova's start) is unobservable.
    pub first_seen_state: Option<u8>,
    /// Index in the fake's transitions of the first one after that first reading.
    pub first_seen_transition: usize,
    /// That first reading showed a wake of the previous run under way: 0x00, no boot lock.
    first_seen_waking: bool,
    /// Drain events after every call (the default); off for overflow scenarios.
    pub drain: bool,
    /// Deliver the controller's answer to a frame as one rx chunk (merged lines).
    pub merge_rx: bool,
    /// Ground truth: core 0's reset latch as last handed in (`hold_local_resume`).
    pub local_resume_held: bool,
    /// Button `Resumed` decisions at the end of `resumes` that a `ResumeCancelled` takes back
    /// together: counted since the last wake frame taken, active state read by Nova, accepted pause
    /// or other resume decision (a second press keeps the first one's undo, so one cancel ends them
    /// all).
    button_resumes_undoable: usize,
    last_seq: u32,
    last_dropped: u32,
    /// Times of accepted pauses (command in any mode but Off, button `Paused` event).
    pub pauses: Vec<u64>,
    /// Ground truth for the `$SC` bound: installer maximum as handed in.
    pub installer_max_ma: u32,
    /// Ground truth: user limits as handed in (restored or accepted).
    pub user_permanent_ma: u32,
    pub temporary: Option<TemporaryTruth>,
    /// Wall clock handed in to the current Nova run: (at_ms, unix_s).
    pub wall_clock: Option<(u64, u64)>,
    /// Nova's run frames as sent.
    pub run_frames: Vec<RunFrame>,
    /// Ground truth: the controller's answers that carried an active state back to Nova.
    pub active_reads: Vec<ActiveRead>,
    /// Indexes in the fake's transitions of the sleeps that Nova read as such (see
    /// [`Self::note_sleep_read`]).
    sleeps_read: Vec<usize>,
    pub cov: Coverage,
    /// Debug-console frames written, apart from Nova's own `sent`.
    pub console_sent: Vec<Sent>,
    /// (time taken, outcome) of every console command, in order.
    pub console_outcomes: Vec<(u64, ConsoleOutcome)>,
    /// (index in `sent`, request id): Nova's frames tagged as the re-apply of a console
    /// set (design D6).
    pub reapplied: Vec<(usize, u32)>,
    /// Time the controller takes to answer a `$GS` (the clock runs meanwhile; a wake due in
    /// that time is sent first, as its `$AT`).
    pub gs_latency_ms: u64,
    /// For each of Nova's next frames, whether the line loses it.
    pub noise: VecDeque<bool>,
    /// Whether the vehicle must stop drawing [`STOP_MS`] after Nova must pause: on in
    /// `House::with_schedule`.
    pub stops: bool,
    /// The vehicle may draw and must not, on a good line, since then.
    draws_since_ms: Option<u64>,
    /// Nova's latest state reading that tells nothing of its last start.
    read_before_start: Option<Observed<u8>>,
    /// Receive times of the active state readings Nova took (`$GS` replies and `$AT`), in
    /// order, from the link snapshot.
    pub active_read_ms: Vec<u64>,
    next_console_id: u32,
    /// Ground truth of the update hold handed in: (upload, first given at, still given).
    /// The same number given again after a 0 keeps its first time.
    pub update_hold: Option<(u32, u64, bool)>,
    /// The hint this run started with, and its creation time.
    pub hint: Option<(StartHint, u64)>,
    /// The hint may apply to the first reading of this run (oracle's own rule, see the module
    /// documentation; it may say yes when the core says no, never the other way round).
    pub handed_over: bool,
    /// Indices in the fake's transitions and in `events` at this run's start.
    run_transitions_from: usize,
    run_events_from: usize,
    /// `None`: no grid input at all, shedding disabled.
    pub grid: Option<Grid>,
    /// Handed over with the grid readings; off unless a test says so.
    pub schedule: Schedule,
    pub decision: decision::Oracle,
    /// The number of controller boots when Nova last learned of one, until
    /// [`Self::check_resent_corrected`] has judged that one.
    boot_to_judge: Option<u32>,
    /// The last [`Self::drain_events`] did take the events.
    drained: bool,
    /// The last frame of `sent` got no answer.
    unanswered: bool,
    /// The oracles of [`crash`]; `None`: off.
    pub crashes: Option<crash::Crashes>,
    pub limit: limit::Limit,
    /// Handed over with the grid readings: no message, unless a test sends one.
    pub vehicle: vehicle::Vehicle,
    pub flash: flash::Flash,
    pub badges: badge::Badges,
    pub starts: manual::Starts,
    /// What the next restart finds stored: nothing, unless a test says so.
    pub stored: flash::Stored,
    /// The unlocks ([`unlock`]): index in `sent`.
    pub unlocks: Vec<usize>,
    unlocked: Option<unlock::Unlocked>,
    /// The mode and the status right before the unlock of this exchange.
    before_unlock: Option<(Mode, ChargeStatus)>,
    /// Until then Nova may not have read the last boot of the controller, for the tests that care.
    pub unread_boot_until_ms: u64,
    /// An unlock went to a controller that had reset less than a second before: the accepted case
    /// where it starts a charge. Nothing more is judged of this run: the test ends there.
    pub crossed_a_reset: bool,
    /// The link went down and, since then, was not synced and got no news of a controller reboot
    /// (change `m2-stop-while-resyncing`), from the health and the lines delivered.
    in_cut: bool,
    /// The sync generation of each `$FF B` of this run refused by a controller without a button
    /// (change `m3-restart-without-button`).
    button_refusals: Vec<u32>,
    /// `settings_rev` when the events were last drained.
    last_rev: u32,
    /// The screen wanted, if any, the display commands sent (apart from `sent`) and their rules
    /// (change `m4-controller-display`).
    pub display: DisplayWatch,
}

pub fn config() -> ChargerConfig {
    ChargerConfig::new(INSTALLER_MAX_MA)
}

pub fn normal(permanent_ma: u32) -> UserSettings {
    UserSettings {
        mode: Mode::Normal,
        permanent_ma,
        temporary: None,
    }
}

pub const fn by_nova(cause: PauseCause) -> ChargeStatus {
    ChargeStatus::Paused { cause }
}

/// Also the status of a sleep that Nova cannot explain.
pub const BY_USER: ChargeStatus = by_nova(PauseCause::UserPause);

impl ChargerHarness {
    pub fn new(cfg: ChargerConfig, settings: UserSettings, ctl: FakeController) -> Self {
        let mut ch = Charger::new(cfg, settings);
        ch.restore_rfid(RfidPolicy::FREE);
        ChargerHarness {
            ch,
            ctl,
            now: 0,
            sent: Vec::new(),
            events: Vec::new(),
            mode_off: settings.mode == Mode::Off,
            installer_writes: false,
            resumes: Vec::new(),
            sleep_found: None,
            taken_for_a_plug: Vec::new(),
            run_frames: Vec::new(),
            active_reads: Vec::new(),
            sleeps_read: Vec::new(),
            nova_start_ms: 0,
            first_seen_state: None,
            first_seen_waking: false,
            first_seen_transition: 0,
            drain: true,
            merge_rx: false,
            local_resume_held: false,
            button_resumes_undoable: 0,
            last_seq: 0,
            last_dropped: 0,
            pauses: Vec::new(),
            installer_max_ma: cfg.installer_max_ma,
            user_permanent_ma: settings.permanent_ma,
            temporary: restored_temporary(settings),
            wall_clock: None,
            cov: Coverage::default(),
            console_sent: Vec::new(),
            console_outcomes: Vec::new(),
            reapplied: Vec::new(),
            gs_latency_ms: 0,
            noise: VecDeque::new(),
            stops: false,
            draws_since_ms: None,
            read_before_start: None,
            active_read_ms: Vec::new(),
            next_console_id: 0,
            update_hold: None,
            hint: None,
            handed_over: false,
            run_transitions_from: 0,
            run_events_from: 0,
            grid: None,
            schedule: Schedule::default(),
            decision: decision::Oracle::new(settings.mode),
            boot_to_judge: None,
            drained: true,
            unanswered: false,
            crashes: None,
            limit: limit::Limit::default(),
            vehicle: vehicle::Vehicle::default(),
            flash: flash::Flash::new(flash::Stored::default()),
            stored: flash::Stored::default(),
            badges: badge::Badges::default(),
            starts: manual::Starts::default(),
            unlocks: Vec::new(),
            unlocked: None,
            before_unlock: None,
            unread_boot_until_ms: 0,
            crossed_a_reset: false,
            in_cut: false,
            button_refusals: Vec::new(),
            last_rev: 0,
            display: DisplayWatch::default(),
        }
    }

    /// Default config, limit `permanent_ma`, synced and settled for 5000 ms.
    pub fn started(ctl: FakeController, permanent_ma: u32) -> Self {
        let mut h = ChargerHarness::new(config(), normal(permanent_ma), ctl);
        h.start();
        h.advance(5000);
        h
    }

    pub fn start(&mut self) {
        self.hand_over_grid();
        self.ch.handle_tick(self.now);
        self.pump();
    }

    /// Nova reboot: a fresh charger with the given settings, same controller and clock.
    pub fn restart_nova(&mut self, settings: UserSettings) {
        let cfg = *self.ch.config();
        self.restart_nova_with(cfg, settings);
    }

    /// [`Self::restart_nova`] with the configuration the new run boots with (a factory reset
    /// erased the installer record, so it differs from the old run's).
    pub fn restart_nova_with(&mut self, cfg: ChargerConfig, settings: UserSettings) {
        self.restart(cfg, settings, None);
    }

    /// [`Self::restart_nova`] with the hand-over hint created at `created_ms`.
    pub fn restart_nova_handover(&mut self, settings: UserSettings, created_ms: u64) {
        let cfg = *self.ch.config();
        self.restart(cfg, settings, Some((StartHint::OwnPause, created_ms)));
    }

    /// [`Self::restart_nova`] after a loss of its supply, as its reset cause tells.
    pub fn restart_nova_after_a_dip(&mut self, settings: UserSettings) {
        let cfg = *self.ch.config();
        self.restart(cfg, settings, Some((StartHint::SupplyDip, self.now)));
    }

    /// [`Self::crash_nova_blind`] with an immediate restart.
    pub fn crash_nova(&mut self) -> bool {
        self.crash_nova_blind(0, crash::Blind::Nothing, 0, false)
    }

    fn restart(&mut self, cfg: ChargerConfig, settings: UserSettings, hint: Hint) {
        let stored = core::mem::take(&mut self.stored);
        let mut ch = Charger::new(cfg, settings);
        ch.restore_session(&stored.meter, stored.limit);
        // The options before the stored badge policy, as the firmware does.
        self.restart_starts(&mut ch);
        ch.restore_rfid(self.badges.policy());
        if let Some((hint, created_ms)) = hint {
            ch.set_start_hint(hint, created_ms);
        }
        self.ch = ch;
        self.hint = hint;
        self.handed_over = false;
        // The hold lives in core 0's RAM: a Nova restart loses it.
        self.update_hold = None;
        self.run_transitions_from = self.ctl.transitions.len();
        self.run_events_from = self.events.len();
        self.local_resume_held = false;
        self.forget_button_resumes();
        self.installer_max_ma = cfg.installer_max_ma;
        self.mode_off = settings.mode == Mode::Off;
        self.user_permanent_ma = settings.permanent_ma;
        self.temporary = restored_temporary(settings);
        self.wall_clock = None;
        self.nova_start_ms = self.now;
        self.first_seen_state = None;
        // A user pause is not persisted: the new run starts without one.
        self.pauses.clear();
        self.sleep_found = None;
        self.decision.restart(settings.mode);
        self.limit.restart(&stored);
        self.badges.restart();
        self.vehicle.restart();
        self.vehicle.follow(&self.ch, self.now);
        self.limit.follow(&self.ch, self.now, &self.vehicle);
        self.flash = flash::Flash::new(stored);
        self.run_frames.clear();
        self.active_reads.clear();
        self.last_seq = 0;
        self.last_dropped = 0;
        self.last_rev = 0;
        self.display.restart();
        self.in_cut = false;
        self.button_refusals.clear();
        self.start();
    }

    pub fn status(&self) -> ChargeStatus {
        self.ch.state(self.now).status
    }

    pub fn health(&self) -> Health {
        self.ch.link().health()
    }

    pub fn command(&mut self, cmd: Command) -> Result<u32, Rejected> {
        self.hand_over_options();
        self.hand_over_badges();
        let before = self.ch.state(self.now);
        let was_off = self.mode_off;
        let expected = match cmd {
            Command::SetSessionLimit(value) => self.limit.answer(value, &self.vehicle, self.now),
            _ => None,
        };
        let r = self.ch.command(self.now, cmd);
        if let Some(expected) = expected {
            assert_eq!(r.map(|_| ()), expected, "{cmd:?} at {}", self.now);
        }
        if r.is_ok() {
            let decides = match cmd {
                Command::SetMode(Mode::Normal | Mode::Solar | Mode::Scheduled) => was_off,
                Command::Resume | Command::Boost { .. } => true,
                Command::Pause => !was_off,
                _ => false,
            };
            if cmd == Command::Resume {
                self.judge_remote_start(&before);
                self.started_by_hand(&before);
            }
            if cmd == Command::SetMode(Mode::Normal) {
                self.normal_chosen(&before);
            }
            if decides {
                self.forget_button_resumes();
            }
            match cmd {
                Command::SetMode(Mode::Off) => self.mode_off = true,
                Command::SetMode(Mode::Normal | Mode::Solar | Mode::Scheduled) => {
                    self.mode_off = false;
                    let chosen = cmd != Command::SetMode(before.settings.mode);
                    let sun_or_schedule = chosen && cmd != Command::SetMode(Mode::Normal);
                    if was_off {
                        self.limit.resumed();
                    }
                    if was_off || sun_or_schedule {
                        // Before the presses that can still be taken back.
                        let at = self.resumes.len() - self.button_resumes_undoable;
                        self.resumes.insert(at, self.now);
                    }
                }
                Command::Resume | Command::Boost { .. } => {
                    if let Command::Boost { duration_s } = cmd {
                        self.decision.boost(self.now, duration_s);
                    }
                    self.limit.resumed();
                    self.resumes.push(self.now);
                }
                Command::SetPermanentLimit { limit_ma } => self.user_permanent_ma = limit_ma,
                Command::SetTemporaryLimit {
                    limit_ma,
                    duration_s,
                } => {
                    // Accepted, so a plausible wall clock was handed in.
                    let unix_s = self.unix_now_s().unwrap_or(0);
                    self.temporary = Some(TemporaryTruth {
                        limit_ma,
                        set_at_unix_s: unix_s,
                        until_unix_s: unix_s.saturating_add(u64::from(duration_s)),
                        until_ms: Some(
                            self.now
                                .saturating_add(u64::from(duration_s).saturating_mul(1000)),
                        ),
                    });
                }
                Command::ClearTemporaryLimit => self.temporary = None,
                Command::SetSessionLimit(value) => {
                    let counters = self.ch.state(self.now).energy;
                    self.limit.set(value, &counters);
                }
                Command::ClearSessionLimit => self.limit.clear(),
                Command::StopBoost => self.decision.stop_boost(),
                Command::Pause if !was_off => {
                    self.decision.paused();
                    self.pauses.push(self.now);
                }
                Command::Pause => {}
            }
        }
        self.pump();
        r.map(|a| a.settings_rev)
    }

    /// Core 0's firmware update hold, as read before each input call (0: none). Returns what
    /// the charger returned (its bound passed, reported once).
    pub fn hold_for_update(&mut self, upload: u32) -> bool {
        self.update_hold = match self.update_hold {
            _ if upload == 0 => self.update_hold.map(|(n, at, _)| (n, at, false)),
            Some((n, at, _)) if n == upload => Some((n, at, true)),
            _ => Some((upload, self.now, true)),
        };
        let expired = self.ch.hold_for_update(self.now, upload);
        self.pump();
        let state = self.ch.state(self.now);
        if state.closed.contains(Gate::FirmwareUpdate) {
            self.cov.update_gate = true;
        }
        // The hold is applied in this call (I1): the gate, the pause target and its echo.
        if self.hold_in_force() {
            let (n, at, _) = self.update_hold.expect("in force");
            assert!(
                state.closed.contains(Gate::FirmwareUpdate),
                "at {}",
                self.now
            );
            assert_eq!(state.requested, ControllerTarget::Pause, "at {}", self.now);
            assert_eq!(
                state.update_hold.map(|u| (u.upload, u.since_ms)),
                Some((n, at)),
                "at {}",
                self.now
            );
        } else {
            assert!(
                !state.closed.contains(Gate::FirmwareUpdate),
                "at {}",
                self.now
            );
        }
        expired
    }

    /// Ground truth: the update hold handed in is in force now.
    pub fn hold_in_force(&self) -> bool {
        self.update_hold
            .is_some_and(|(_, at, given)| given && self.now.saturating_sub(at) < HOLD_MAX_MS)
    }

    /// Core 0's factory reset latch, as read before each input call.
    pub fn hold_local_resume(&mut self, held: bool) {
        self.local_resume_held = held;
        self.ch.hold_local_resume(held);
        if held {
            self.badges.reset_begins();
            self.starts.reset_begins();
        }
        self.pump();
    }

    /// The grid voltage alone, as core 1 hands it over at each control turn.
    pub fn observe_voltage(&mut self, rev: u32, reading: Option<RawReading>) {
        let mut readings = [None; Quantity::COUNT];
        readings[Quantity::GridVoltage.index()] = reading;
        let configured = 1 << Quantity::GridVoltage.index();
        self.ch
            .observe_grid(rev, configured, &readings, OVERRUN_DELAY_S);
    }

    /// The start of a control turn: the levels, then the readings of one snapshot.
    pub fn hand_over_grid(&mut self) {
        self.hand_over_options();
        self.hand_over_badges();
        self.ch.set_schedule(self.schedule);
        if let Some(grid) = &self.grid {
            self.ch.set_shedding(grid.settings);
            self.ch.set_solar(grid.solar);
            self.ch.observe_grid(
                grid.rev,
                grid.configured,
                &grid.readings,
                grid.overrun_delay_s,
            );
        }
        self.vehicle.hand_over(&mut self.ch);
        // Judged now: a press read in this turn finds the limit reached.
        self.limit.judge(&self.vehicle, self.now);
    }

    /// Core 0 stored this schedule: a control turn.
    pub fn set_schedule(&mut self, schedule: Schedule) {
        self.schedule = schedule;
        self.hand_over_grid();
        self.ch.handle_tick(self.now);
        self.pump();
    }

    /// The value of the load shedding cap in the last resolution.
    pub fn shedding_cap_ma(&self) -> Option<u32> {
        self.cap_ma(CapSource::LoadShedding)
    }

    pub fn solar_cap_ma(&self) -> Option<u32> {
        self.cap_ma(CapSource::Solar)
    }

    fn cap_ma(&self, source: CapSource) -> Option<u32> {
        let caps = self.ch.state(self.now).caps;
        let cap = caps.iter().find(|c| c.source == source)?;
        cap.state.value_ma()
    }

    /// The lower of the two caps that follow the grid readings.
    fn grid_cap_ma(&self) -> Option<u32> {
        let caps = [self.shedding_cap_ma(), self.solar_cap_ma()];
        caps.into_iter().flatten().min()
    }

    /// Only the solar cap closes the gate, with the option on, whether or not a badge is missing.
    pub fn waits_for_sun(&self) -> bool {
        self.sun_alone_closes(self.ch.state(self.now).closed.without(Gate::Rfid))
    }

    /// Only the lack of sun or the schedule closes a gate.
    pub fn only_waits(&self) -> bool {
        self.wait_alone_closes(self.ch.state(self.now).closed)
    }

    fn sun_alone_closes(&self, closed: Gates) -> bool {
        self.solar_cap_ma().is_some()
            && self.solar_enabled()
            && closed.iter().eq([Gate::BelowMinimum])
            && self.other_caps_allow()
    }

    fn wait_alone_closes(&self, closed: Gates) -> bool {
        let schedule = closed.iter().eq([Gate::Schedule]) && self.other_caps_allow();
        schedule || self.sun_alone_closes(closed)
    }

    /// Every cap but the solar one is 6 A at least.
    fn other_caps_allow(&self) -> bool {
        let caps = self.ch.state(self.now).caps;
        let mut others = caps.iter().filter(|c| c.source != CapSource::Solar);
        others.all(|c| c.state.value_ma().is_none_or(|ma| ma >= MIN_LIMIT_MA))
    }

    fn solar_enabled(&self) -> bool {
        self.grid.as_ref().is_some_and(|g| g.solar.enabled)
    }

    pub fn set_installer_max(&mut self, max_ma: u32) {
        let phases = self.ch.config().installer_phases;
        self.set_installer(max_ma, phases);
    }

    pub fn set_installer(&mut self, max_ma: u32, phases: u8) {
        self.installer_max_ma = max_ma;
        self.ch.set_installer(self.now, max_ma, phases);
        self.pump();
    }

    pub fn set_wall_clock(&mut self, unix_s: u64) {
        self.wall_clock = Some((self.now, unix_s));
        // A restored temporary limit gets its end from the first plausible clock (D7).
        if let Some(t) = self.temporary.filter(|t| t.until_ms.is_none()) {
            if unix_s >= PLAUSIBLE_UNIX_S && unix_s >= t.set_at_unix_s {
                self.temporary = (unix_s < t.until_unix_s).then(|| {
                    let left_s = (t.until_unix_s - unix_s).min(u64::from(TEMPORARY_MAX_S));
                    TemporaryTruth {
                        until_ms: Some(self.now.saturating_add(left_s * 1000)),
                        ..t
                    }
                });
            }
        }
        self.ch.set_wall_clock(self.now, unix_s);
        self.pump();
    }

    pub fn unix_now_s(&self) -> Option<u64> {
        self.wall_clock
            .map(|(at_ms, unix_s)| unix_s.saturating_add(self.now.saturating_sub(at_ms) / 1000))
    }

    /// Deliver controller bytes, then exchange frames until quiet.
    pub fn inject(&mut self, bytes: &[u8]) {
        self.receive(bytes);
        self.pump();
    }

    /// Deliver controller bytes without taking any frame. A control turn: the readings first.
    pub fn receive(&mut self, bytes: &[u8]) {
        self.hand_over_grid();
        self.display.delivered(self.now, bytes);
        let after_gs = !self.display.is_last && self.sent.last().is_some_and(|s| s.body == "GS");
        self.note_readings(bytes, after_gs);
        let known = self.ch.link().snapshot().state;
        // A reading in the chunk of the answer may be from before it.
        let waits = |c: RunCommand| c.outcome == RunOutcome::Pending;
        let waited = self.ch.link().snapshot().run_command.is_some_and(waits);
        let in_cut = self.in_cut;
        let last = |head: &[u8]| bytes.windows(4).rposition(|w| w == head);
        self.badges.at_first = last(b"$AT ").is_some_and(|at| last(b"$OK ") > Some(at));
        self.ch.handle_bytes(self.now, bytes);
        if badge::car_before_the_last_at(bytes) {
            self.badges.follow_late_car();
        }
        self.starts.late_lines(bytes);
        let has = |head: &[u8]| bytes.windows(head.len()).any(|w| w == head);
        if has(b"$AB ") {
            self.badges.boot_read = self.ch.link().snapshot().state;
        }
        // An `$AB`, or a `$GS` that shows a reboot: the resync it ends starts again.
        if has(b"$AB ") || (after_gs && has(b"$OK ") && self.health() == Health::Syncing) {
            self.in_cut = false;
        }
        if let Some(o) = self.ch.link().snapshot().state {
            let change = known.map(|k| k.value) != Some(0xFE);
            if o.value == 0xFE && (change || (in_cut && known != Some(o))) {
                self.note_sleep_read();
                if !change && self.no_press_acts() {
                    self.taken_for_a_plug.extend(self.latest_sleep());
                }
            }
            if known != Some(o) && !waited {
                self.judge_wake_outcome(o.value);
            }
            let new = self.active_read_ms.last() != Some(&o.observed_at_ms);
            let active = matches!(o.value, 0x01..=0x03) && new;
            if active {
                self.active_read_ms.push(o.observed_at_ms);
            }
            // The late `$AT` of a wake, in one chunk with the `$AT fe` of the sleep after it: the
            // snapshot holds the sleep only, but Nova read both, in that order.
            let before_sleep =
                (o.value == 0xFE && o.observed_at_ms == self.now && wake_then_sleep(bytes))
                    .then(|| self.ctl.transitions.iter().rposition(|t| t.to == 0xFE))
                    .flatten();
            let read = active.then_some(self.ctl.transitions.len());
            if let Some(transitions_after) = read.or(before_sleep) {
                // An `$AT` that answers no frame counts too, but not while a lost `$FS` waits for
                // its reply: only what is read after its outcome tells that nobody slept from it.
                let timeout_ms = u64::from(self.ch.link().config().reply_timeout_ms);
                let waits = self.run_frames.last().is_some_and(|f| {
                    let sent_ms = self.sent[f.sent_idx].at_ms;
                    f.fs && f.lost && self.now <= sent_ms.saturating_add(timeout_ms)
                });
                if !waits {
                    self.active_reads.push(ActiveRead {
                        sent_idx: self.sent.len(),
                        transitions_after,
                    });
                }
            }
        }
        self.drain_events();
    }

    /// Submit a console command typed as `text`, sent within the 3000 ms window, then
    /// exchange frames until quiet. `Ok(id)`: accepted; its outcome lands in
    /// `console_outcomes`.
    pub fn console(&mut self, text: &str) -> Result<u32, ConsoleOutcome> {
        let command = ConsoleCommand::parse(text.as_bytes()).expect("a console command");
        self.next_console_id += 1;
        let id = self.next_console_id;
        let request = ConsoleRequest {
            id,
            command,
            send_by_ms: self.now.saturating_add(CONSOLE_SEND_WINDOW_MS),
        };
        let r = self.ch.console_submit(self.now, request);
        self.pump();
        r.map(|()| id)
    }

    /// The outcome of console request `id`, once it ended.
    pub fn console_outcome(&self, id: u32) -> Option<ConsoleOutcome> {
        self.console_outcomes
            .iter()
            .find(|(_, o)| o.id == id)
            .map(|(_, o)| o.clone())
    }

    /// Bodies of the console frames written.
    pub fn console_bodies(&self) -> Vec<&str> {
        self.console_sent.iter().map(|s| s.body.as_str()).collect()
    }

    /// Take frames up to the first that is not for the display. A display command has its whole
    /// exchange here: the oracles of everything else do not see it.
    fn next_frame(&mut self) -> Option<Frame> {
        let mut answered = false;
        loop {
            let ch = &mut self.ch;
            self.display.hand_over(self.now, |s| ch.set_screen(s));
            let frame = self.ch.poll_transmit(self.now)?;
            let console = self.ch.console_send_by().is_some();
            let (body, seq) = parse_frame(frame.as_bytes());
            let link = self.ch.link();
            if !self
                .display
                .frame_sent(self.now, frame.as_bytes(), (&body, seq), link, console)
            {
                assert!(!answered, "{body} was due before a display command");
                return Some(frame);
            }
            let chunks = self.ctl.on_frame_chunks(self.now, frame.as_bytes());
            for chunk in &chunks {
                self.receive(chunk);
            }
            answered = self.display.is_quiet(&chunks);
        }
    }

    /// Take one frame and return the controller's answer as rx chunks, not delivered.
    pub fn send_one(&mut self) -> Option<Vec<Vec<u8>>> {
        let frame = self.next_frame()?;
        let (body, _) = parse_frame(frame.as_bytes());
        if self.ch.console_send_by().is_some() {
            self.check_console_frame(&body);
            if body == "FE" {
                self.badges.wake_begins();
            }
            self.console_sent.push(Sent {
                at_ms: self.now,
                body,
            });
            self.ctl.from_console = true;
            let chunks = self.ctl.on_frame_chunks(self.now, frame.as_bytes());
            self.ctl.from_console = false;
            self.drain_events();
            return Some(chunks);
        }
        self.check_after_unlock();
        self.check_frame(&body);
        let is_unlock = self.is_unlock(&body);
        assert!(
            !matches!(body.as_str(), "FE" | "SB") || !self.ch.own_pause_to_hand_over(),
            "{body} at {} while the pause is still offered for a hand-over",
            self.now
        );
        let sent_idx = self.sent.len();
        let cut = self.ctl.mute;
        let lost = self.noise.pop_front().unwrap_or(false);
        self.ctl.mute |= lost;
        if let Some(id) = self.ch.console_reapplied() {
            self.reapplied.push((sent_idx, id));
        }
        if matches!(body.as_str(), "FS" | "FE") {
            self.run_frames.push(RunFrame {
                sent_idx,
                transitions_before: self.ctl.transitions.len(),
                fs: body == "FS",
                lost: self.ctl.mute,
                answered: false,
                outcome_read: false,
            });
        }
        // An unlock ends no pause: the resume can still be taken back.
        if matches!(body.as_str(), "FE" | "SB") && !is_unlock {
            self.forget_button_resumes();
        }
        let is_gs = body == "GS";
        let is_fe = body == "FE";
        let is_sb = body == "SB";
        let is_ff_b = body.starts_with("FF B ");
        self.sent.push(Sent {
            at_ms: self.now,
            body,
        });
        if is_gs && self.gs_latency_ms > 0 {
            self.now = self
                .now
                .saturating_add(self.gs_latency_ms)
                .min(CLOCK_END_MS);
            self.ctl.tick(self.now);
            let at = self.ctl.take_wake_at();
            if !at.is_empty() {
                self.receive(&at);
            }
        }
        if is_fe || is_sb {
            self.badges.wake_begins();
        }
        let asleep_read = self.ch.link().snapshot().state.map(|o| o.value) == Some(0xFE);
        if is_fe || (is_sb && !is_unlock && !asleep_read) {
            self.badges.wake_sent();
            self.starts.wake_sent();
        }
        if is_fe || (is_sb && !is_unlock) {
            self.read_before_start = self.ch.link().snapshot().state;
        }
        let asleep_before = self.ctl.state == 0xFE;
        let chunks = self.ctl.on_frame_chunks(self.now, frame.as_bytes());
        if lost {
            self.ctl.mute = cut;
        }
        if is_unlock {
            self.note_unlock(sent_idx);
        }
        let answered = chunks
            .iter()
            .any(|c| c.windows(4).any(|w| matches!(w, b"$OK " | b"$NK ")));
        self.unanswered = !answered;
        let refused = chunks.iter().any(|c| c.starts_with(b"$NK "));
        if is_ff_b && refused && self.ctl.button == FrontButton::Absent {
            let generation = self.ch.link().snapshot().sync_generation;
            self.button_refusals.push(generation);
        }
        if is_fe {
            if let Some(f) = self.run_frames.last_mut() {
                f.answered = answered;
            }
            let done = answered || (asleep_before && self.ctl.state != 0xFE);
            self.decision.start_sent(self.now, Some(done));
        } else if is_sb && !is_unlock {
            self.decision.start_sent(self.now, None);
        }
        let at_active = chunks.iter().any(|c| {
            c.windows(7)
                .any(|w| matches!(w, b"$AT 01 " | b"$AT 02 " | b"$AT 03 "))
        });
        let gs_active = is_gs && !chunks.is_empty() && matches!(self.ctl.state, 0x01..=0x03);
        if at_active || gs_active {
            self.active_reads.push(ActiveRead {
                sent_idx,
                transitions_after: self.ctl.transitions.len(),
            });
        }
        if is_gs && !chunks.is_empty() && self.ctl.state == 0xFE {
            self.note_sleep_read();
        }
        self.drain_events();
        Some(chunks)
    }

    pub fn step(&mut self) -> bool {
        self.before_unlock = None;
        let Some(chunks) = self.send_one() else {
            return false;
        };
        if self.merge_rx {
            self.receive(&chunks.concat());
        } else {
            for chunk in chunks {
                self.receive(&chunk);
            }
        }
        self.check_unlock_ends_no_pause();
        true
    }

    pub fn pump(&mut self) {
        self.check_after_unlock();
        self.drain_events();
        for _ in 0..1000 {
            if !self.step() {
                self.check_resent_corrected();
                self.check_access();
                self.check_starts();
                self.check_offer();
                self.check_stopped();
                return;
            }
        }
        let tail = &self.sent[self.sent.len().saturating_sub(6)..];
        panic!(
            "more than 1000 frames at t = {} ms, last: {tail:?}",
            self.now
        );
    }

    /// Advance the virtual clock by `ms` (not past [`CLOCK_END_MS`]), waking at every
    /// charger deadline.
    pub fn advance(&mut self, ms: u64) {
        let end = self.now.saturating_add(ms).min(CLOCK_END_MS);
        for _ in 0..1_000_000 {
            if self.now >= end {
                return;
            }
            let next = self
                .ch
                .next_deadline_ms()
                .unwrap_or(end)
                .min(self.ctl.next_event_ms().unwrap_or(end))
                .max(self.now.saturating_add(1))
                .min(end);
            self.now = next;
            self.ctl.tick(self.now);
            let at = self.ctl.take_wake_at();
            if !at.is_empty() {
                self.receive(&at);
            }
            self.hand_over_grid();
            self.ch.handle_tick(self.now);
            self.pump();
            if self.now >= end {
                return;
            }
        }
        panic!("advance did not reach {end}");
    }

    /// Advance until `cond` holds; panics after `max_ms`.
    pub fn advance_until(&mut self, max_ms: u64, mut cond: impl FnMut(&Self) -> bool) {
        let end = self.now.saturating_add(max_ms).min(CLOCK_END_MS);
        while !cond(self) {
            assert!(self.now < end, "condition not met within {max_ms} ms");
            self.advance(10);
        }
    }

    /// The line is back after a cut: exchange frames up to the first one of the resync that the
    /// controller answers, and no further. `false`: none is, because the link never went down, is
    /// "unsupported", or the clock is at its end.
    pub fn start_resync(&mut self) -> bool {
        self.ctl.mute = false;
        for _ in 0..1000 {
            if self.health() == Health::Syncing {
                return true;
            }
            if !self.step() {
                self.jump(10);
                self.ch.handle_tick(self.now);
                self.drain_events();
            }
        }
        false
    }

    /// Jump the clock without waking anything.
    pub fn jump(&mut self, ms: u64) {
        self.now = self.now.saturating_add(ms).min(CLOCK_END_MS);
        self.ctl.tick(self.now);
        let at = self.ctl.take_wake_at();
        if !at.is_empty() {
            self.receive(&at);
        }
    }

    pub fn drain_events(&mut self) {
        match self.health() {
            Health::Down => self.in_cut = true,
            Health::Up => self.in_cut = false,
            Health::Syncing | Health::Unsupported => {}
        }
        while let Some(outcome) = self.ch.take_console_outcome() {
            self.console_outcomes.push((self.now, outcome));
        }
        if self.first_seen_state.is_none() && self.ch.link().snapshot().state.is_some() {
            self.first_seen_state = Some(self.ctl.state);
            self.first_seen_transition = self.ctl.transitions.len();
            self.first_seen_waking = self.ctl.state == 0x00 && !self.ctl.boot_locked;
            self.judge_handover();
            self.judge_first_reading();
        }
        if self.temporary_active() {
            self.cov.temporary_active = true;
        }
        self.forget_undoable_after_an_active_read();
        let state = self.ch.state(self.now);
        self.follow_badges(&state);
        self.follow_starts(&state);
        let closed = !state.closed.is_empty();
        if closed || self.start_outcome_read() {
            self.decision.start_ended();
        }
        let late = !core::mem::replace(&mut self.drained, self.drain);
        if !self.drain {
            return;
        }
        let dropped = self.ch.state(self.now).events_dropped;
        if dropped > 0 {
            self.cov.events_dropped = true;
        }
        let mut gap = dropped.wrapping_sub(self.last_dropped);
        self.last_dropped = dropped;
        let (lost, settings_events) = (gap > 0, self.settings_events());
        while let Some(e) = self.ch.poll_event() {
            assert_eq!(
                e.seq,
                self.last_seq.wrapping_add(1).wrapping_add(gap),
                "event seq gap not explained by {gap} dropped: {e:?}"
            );
            gap = 0;
            self.last_seq = e.seq;
            match e.kind {
                EventKind::Button {
                    action: ButtonAction::Resumed,
                    ..
                } => {
                    assert!(
                        !self.local_resume_held,
                        "button resume decided at {} while held",
                        self.now
                    );
                    self.limit.resumed();
                    self.resumes.push(self.now);
                    self.button_resumes_undoable += 1;
                    self.started_by_hand(&state);
                }
                // The decisions recorded by their `Resumed` events were taken back unsent.
                EventKind::Button {
                    action: ButtonAction::ResumeCancelled,
                    ..
                } => {
                    self.starts.cancelled();
                    let n = core::mem::take(&mut self.button_resumes_undoable);
                    self.resumes.truncate(self.resumes.len().saturating_sub(n));
                }
                EventKind::Button {
                    action: ButtonAction::Paused,
                    ..
                } => {
                    self.decision.paused();
                    self.pauses.push(self.now);
                    self.forget_button_resumes();
                }
                EventKind::ControllerRebooted { .. } => {
                    self.decision.start_ended();
                    // An event read late may be about an earlier boot.
                    self.boot_to_judge = (!late).then_some(self.ctl.boots);
                }
                _ => {}
            }
            self.events.push(e);
        }
        self.forget_undoable_after_an_active_read();
        // Core 0 stores the settings and the session limit on that event.
        let rev = self.ch.state(self.now).settings_rev;
        let changed = rev != std::mem::replace(&mut self.last_rev, rev);
        assert!(
            lost || changed == (self.settings_events() > settings_events),
            "settings revision {rev} at {}: changed {changed}",
            self.now
        );
        // Its resumes are among the events.
        self.vehicle.follow(&self.ch, self.now);
        self.limit.follow(&self.ch, self.now, &self.vehicle);
        self.flash.follow(&self.ch, self.now);
        let given = decision::Given {
            now_ms: self.now,
            unix_s: self.unix_now_s(),
            schedule: &self.schedule,
            seed: self.ch.config().schedule_seed,
            solar_enabled: self.solar_enabled(),
            session_wh: self.limit.session_wh(&self.ch.state(self.now).energy),
        };
        self.decision.follow(&self.ch, given);
    }

    /// Nova read what became of its last `$FE` or `$SB`: any state but the 0x00 on the way, or the
    /// sleep that a `$FE` without a final answer may not have ended. Nor what is read while the `$FE`
    /// waits for its reply: on the wire, it may be from before the wake (`m2-solar-divert` D4). But a
    /// sleep after a state read as awake is a stop, and ends the start as any pause does.
    fn start_outcome_read(&mut self) -> bool {
        let snapshot = self.ch.link().snapshot();
        let read = snapshot.state;
        let waits = |c: RunCommand| c.op == RunOp::Enable && c.outcome == RunOutcome::Pending;
        let awake = |o: Observed<u8>| matches!(o.value, 0x01..=0x03);
        let stopped =
            self.read_before_start.is_some_and(awake) && read.is_some_and(|o| o.value == 0xFE);
        if snapshot.run_command.is_some_and(waits) {
            self.read_before_start = read;
        }
        stopped
            || self.decision.start_in_progress()
                && read != self.read_before_start
                && read.is_some_and(|o| {
                    o.value != 0x00 && !(o.value == 0xFE && self.decision.start_unanswered())
                })
    }

    /// The first reading of a run that started with the hand-over hint: whether the hint may
    /// apply, by the oracle's own rule; and, when the core took the first sleep as its own,
    /// that the rule allowed it (I7).
    ///
    /// The conditions "link up" (`Health::Up` when the reading is judged) and "less than
    /// [`HANDOVER_MAX_MS`] from the hint's creation" mirror the core's on purpose: they are
    /// the spec's I7 thresholds, not something the oracle derives on its own. The reboot
    /// condition is the oracle's own, from the fake controller's transitions, and so is the
    /// boot lock, which also shows a reboot before this run (change
    /// `m2-pause-across-restart` P11).
    fn judge_handover(&mut self) {
        let Some((hint, from_ms)) = self.hint else {
            return;
        };
        let link = self.ch.link();
        let Some(reading) = link.snapshot().state else {
            return;
        };
        let rebooted = self.ctl.transitions[self.run_transitions_from..]
            .iter()
            .any(|t| t.cause == Cause::Boot)
            || self.events[self.run_events_from..]
                .iter()
                .any(|e| matches!(e.kind, EventKind::ControllerRebooted { .. }));
        let up = link.health() == Health::Up;
        self.handed_over = self.first_seen_state == Some(0xFE)
            && reading.value == 0xFE
            && up
            && reading.observed_at_ms.saturating_sub(from_ms) < HANDOVER_MAX_MS
            && !rebooted
            && match hint {
                StartHint::OwnPause => !self.ctl.boot_locked,
                // The boot lock says nothing: that controller too slept by Nova's `$FS`.
                StartHint::SupplyDip => {
                    self.is_armed()
                        && self.starts.is_given()
                        && !(self.ctl.delay_timer_valid || self.ctl.delay_timer_window)
                }
            };
        let status = self.ch.state(self.now).status;
        // Mode Off hides whose pause it is. A sleep shown as a free charger is Nova's pause too.
        let nova_pause = matches!(
            status,
            ChargeStatus::Disconnected
                | ChargeStatus::Paused {
                    cause: PauseCause::Gate | PauseCause::MinOffTime | PauseCause::Resuming
                }
        );
        if reading.value == 0xFE {
            if nova_pause {
                self.cov.handover_applied = true;
            } else if status == BY_USER {
                self.cov.handover_refused = true;
            }
        }
        assert!(
            !(reading.value == 0xFE && nova_pause) || self.handed_over,
            "first sleeping reading at {} taken as Nova's pause without a valid hand-over \
             ({hint:?} from {from_ms}, link up {up}, rebooted {rebooted})",
            self.now
        );
    }

    /// The first state that this run of Nova read: asleep, nothing tells it why without a valid
    /// hand-over.
    fn judge_first_reading(&mut self) {
        let read = self.ch.link().snapshot().state.map(|o| o.value);
        let asleep = self.first_seen_state == Some(0xFE) && read == Some(0xFE);
        let own_pause = self.run_frames.iter().any(|f| f.fs && !f.lost);
        if asleep && !self.handed_over && !own_pause {
            self.sleep_is_found();
        }
    }

    /// Nova read `state`, maybe the first one after the final answer of its `$FE`.
    fn judge_wake_outcome(&mut self, state: u8) {
        let Some(last) = self.run_frames.last_mut() else {
            return;
        };
        let decides = !last.fs && last.answered && !last.outcome_read;
        last.outcome_read |= decides;
        if decides && state == 0xFE && self.ctl.state == 0xFE {
            self.sleep_is_found();
        }
    }

    fn sleep_is_found(&mut self) {
        // No press is taken back over a pause that began since.
        self.forget_button_resumes();
        self.sleep_found = Some(SleepFound {
            at_ms: self.now,
            transitions: self.ctl.transitions.len(),
            resumes: self.resumes.len(),
        });
    }

    /// The button resumes recorded so far can no longer be taken back.
    fn forget_button_resumes(&mut self) {
        self.button_resumes_undoable = 0;
    }

    /// Nova read an active state (its link's latest reading, not a latch): a press resumes
    /// only from 0xFE or 0x00, so the resume is consumed and no longer taken back.
    fn forget_undoable_after_an_active_read(&mut self) {
        let state = self.ch.link().snapshot().state.map(|o| o.value);
        if matches!(state, Some(0x01..=0x03)) {
            self.forget_button_resumes();
        }
    }

    pub fn count(&self, from: usize, body: &str) -> usize {
        self.sent[from..].iter().filter(|s| s.body == body).count()
    }

    pub fn index_of(&self, from: usize, body: &str) -> Option<usize> {
        self.sent[from..]
            .iter()
            .position(|s| s.body == body)
            .map(|i| i + from)
    }

    pub fn bodies_from(&self, from: usize) -> Vec<&str> {
        self.sent[from..].iter().map(|s| s.body.as_str()).collect()
    }

    pub fn control_frames_from(&self, from: usize) -> Vec<&str> {
        self.sent[from..]
            .iter()
            .map(|s| s.body.as_str())
            .filter(|b| {
                b.starts_with("SC") || matches!(*b, "FS" | "FE" | "SB") || b.starts_with("FF")
            })
            .collect()
    }

    pub fn has_event(&self, kind: EventKind) -> bool {
        self.events.iter().any(|e| e.kind == kind)
    }

    pub fn settings_events(&self) -> usize {
        self.events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Settings(_)))
            .count()
    }

    pub fn target(&self) -> Option<TargetKind> {
        self.ch.link().target_in_force().map(|t| t.kind)
    }

    /// Ground truth: the latest sleep that no `$FS` of this Nova run explains, until Nova or a press
    /// wakes the controller. Any other wake leaves the pause in force: Nova read the sleep, or is
    /// taken to know nothing of it.
    fn unexplained_sleep(&self) -> Option<Unexplained> {
        let transitions = &self.ctl.transitions;
        // What came before the first reading is judged by it.
        let from = if self.handed_over {
            self.run_transitions_from
        } else {
            self.first_seen_transition
        };
        let mut latest = None;
        for i in from..=transitions.len() {
            if let Some(found) = self.sleep_found.filter(|f| f.transitions == i) {
                latest = Some(Unexplained {
                    since_ms: found.at_ms,
                    decided: self.resumes.len() > found.resumes,
                });
            }
            let Some(t) = transitions.get(i) else {
                break;
            };
            let missed = i + 1 < transitions.len() && !self.sleeps_read.contains(&i);
            if t.to == 0xFE
                && t.cause != Cause::Nova
                && !missed
                && !self.taken_for_a_plug.contains(&i)
                && !self.lost_pause_before(i)
                && self.stop_unseen(i).is_none()
            {
                latest = Some(Unexplained {
                    since_ms: t.at_ms,
                    decided: self.resumes.iter().any(|r| *r >= t.at_ms),
                });
            }
            let nova_woke = t.cause == Cause::Nova && matches!(t.to, 0x01..=0x03);
            if nova_woke || self.pressed_awake(i) {
                latest = None;
            }
        }
        latest
    }

    /// Ground truth: an unexplained sleep is held, no decision made after it.
    pub fn unexplained_sleep_held(&self) -> bool {
        self.unexplained_sleep().is_some_and(|s| !s.decided)
    }

    /// Transition `i` is a wake by a press as far as Nova can tell: a user pause yields to it.
    fn pressed_awake(&self, i: usize) -> bool {
        let transitions = &self.ctl.transitions;
        let t = transitions[i];
        // `Enable()` goes through 0x00.
        let from = match t.from {
            0x00 if i > 0 => transitions[i - 1].from,
            from => from,
        };
        let by_a_press = match t.cause {
            Cause::Button => true,
            // Only a controller that keeps its button can have been pressed.
            Cause::Own => self.ctl.button == FrontButton::Kept && !self.button_is_novas(),
            _ => false,
        };
        from == 0xFE && matches!(t.to, 0x01..=0x03) && by_a_press
    }

    /// The latest sleep of the controller was read by a `$GS`, or by an `$AT fe` that is a
    /// change for Nova or came while the link was down or in the resync after that (task 6.7 and
    /// change `m2-stop-while-resyncing`).
    fn note_sleep_read(&mut self) {
        self.sleeps_read.extend(self.latest_sleep());
    }

    fn latest_sleep(&self) -> Option<usize> {
        self.ctl.transitions.iter().rposition(|t| t.to == 0xFE)
    }

    /// Nova's latest run frame before transition `idx` is a `$FS` the controller never
    /// got: a sleep then cannot be told apart from that `$FS` with its reply lost, which
    /// the core attributes to Nova (D5 "Attribution"). Such a sleep counts as
    /// explained. The relaxation ends once Nova has read an active state from the controller
    /// after that `$FS` (it provably did not sleep from it), or the controller rebooted.
    fn lost_pause_before(&self, idx: usize) -> bool {
        // Frames sent before the transition, in the order of events rather than of their ms:
        // a `$FS` sent in the same ms as a later press is still the latest one before it
        // (CI 48844887270). The latest `$FS` (spec: "the latest `$FS` of the current
        // controller boot") must be lost, and no run frame sent after it may have reached
        // the controller.
        let frames: Vec<_> = self
            .run_frames
            .iter()
            .filter(|f| f.transitions_before <= idx)
            .collect();
        let Some(last_fs) = frames.iter().rposition(|f| f.fs) else {
            return false;
        };
        if frames[last_fs..].iter().any(|f| !f.lost) {
            return false;
        }
        let fs = frames[last_fs];
        let read_since = self
            .active_reads
            .iter()
            .any(|r| r.sent_idx > fs.sent_idx && r.transitions_after <= idx);
        let rebooted = self.ctl.transitions[fs.transitions_before..idx]
            .iter()
            .any(|t| t.cause == Cause::Boot);
        !read_since && !rebooted
    }

    /// Ground truth: the latest start of the minimum off time from the controller: Nova's
    /// `$FS` from an active state (0x01–0x03, safety review 6.6 item 3), or a reboot from
    /// B or C (item 1, owner decision Q5) once this Nova run has read a state (a reboot
    /// before its first reading is unobservable: the previous state is unknown to it).
    fn last_relay_open_ms(&self) -> Option<u64> {
        let seen = self.first_seen_state.is_some();
        self.ctl
            .transitions
            .iter()
            .enumerate()
            .rev()
            .map(|(i, t)| (i >= self.first_seen_transition, t))
            .find(|(after_first_reading, t)| {
                (t.to == 0xFE && matches!(t.from, 0x01..=0x03) && t.cause == Cause::Nova)
                    || (seen
                        && *after_first_reading
                        && t.cause == Cause::Boot
                        && t.to == 0x00
                        && matches!(t.from, 0x02 | 0x03))
            })
            .map(|(_, t)| t.at_ms)
    }

    /// Accepted limit (owner, 2026-12-29): the relay closed from the 0x00 that this run read first and
    /// opened at `opened_ms`, with no awake state read in between, so the off time runs from Nova's
    /// start only.
    fn ends_an_unseen_wake_of_the_previous_run(&self, opened_ms: u64) -> bool {
        let read = self.nova_start_ms..=opened_ms;
        self.first_seen_state.is_some()
            && self.first_seen_waking
            && matches!(
                &self.ctl.transitions[self.first_seen_transition..],
                [closes, opens, ..] if closes.to == 0x03 && opens.at_ms == opened_ms
            )
            && !self.active_read_ms.iter().any(|at_ms| read.contains(at_ms))
    }

    /// A temporary limit runs now.
    fn temporary_active(&self) -> bool {
        self.temporary
            .and_then(|t| t.until_ms)
            .is_some_and(|until_ms| self.now < until_ms)
    }

    /// Highest current Nova may ask for, from what the harness handed in and the fake's
    /// own maximum (PP rating included), never from the core's resolution.
    pub fn current_bound_ma(&self) -> u32 {
        let permanent_ma = self.user_permanent_ma;
        let user_ma = match self.temporary {
            None => permanent_ma,
            // Restored, end not known yet: the lower of both (D7).
            Some(TemporaryTruth {
                limit_ma,
                until_ms: None,
                ..
            }) => permanent_ma.min(limit_ma),
            // Running: it replaces the permanent limit; 1000 ms of slack after its end for
            // the tick that expires it.
            Some(TemporaryTruth {
                limit_ma,
                until_ms: Some(until_ms),
                ..
            }) => {
                if self.now < until_ms {
                    limit_ma
                } else if self.now < until_ms.saturating_add(1000) {
                    limit_ma.max(permanent_ma)
                } else {
                    permanent_ma
                }
            }
        }
        .max(MIN_LIMIT_MA);
        let controller_ma = u32::from(self.ctl.max_a()) * 1000;
        self.installer_max_ma.min(user_ma).min(controller_ma)
    }

    /// Ground truth: a user pause is held, since `t`: the latest accepted pause of this Nova run, or
    /// the latest unexplained sleep, with no decision nor local wake of the controller after it.
    pub fn user_pause_truth(&self) -> Option<u64> {
        let transitions = &self.ctl.transitions;
        let asked = self.pauses.last().copied().filter(|p| {
            let woken =
                (0..transitions.len()).any(|i| transitions[i].at_ms >= *p && self.pressed_awake(i));
            !woken && !self.resumes.iter().any(|r| r >= p)
        });
        let unexplained = self.unexplained_sleep().filter(|s| !s.decided);
        asked.max(unexplained.map(|s| s.since_ms))
    }

    /// The controller has no button and told Nova so, twice, in this sync generation.
    fn no_button_known(&self) -> bool {
        let generation = self.ch.link().snapshot().sync_generation;
        let refused = self.button_refusals.iter().filter(|g| **g == generation);
        refused.count() >= 2
    }

    /// Nova may know that no press acts on the controller: the button is its own, or absent.
    pub(super) fn no_press_acts(&self) -> bool {
        self.button_is_novas() || self.no_button_known()
    }

    /// An `$SB` that crosses a silent button sleep: the sleep at `stop_ms` put nothing on
    /// the wire, Nova has read no state since, and less than one `$GS` period has passed.
    /// Accepted race (design "Failure modes", task 6.7): the `$SB` only releases the lock
    /// of a sleeping controller, the next `$GS` shows the sleep, and no `$FE` follows (a
    /// `$FE` is still checked without this exemption).
    fn sb_crosses_a_silent_press(&self, stop_ms: u64) -> bool {
        let link = self.ch.link();
        let unread = link
            .snapshot()
            .state
            .is_none_or(|o| o.observed_at_ms <= stop_ms);
        let gs_period_ms = u64::from(link.config().polls.status_ms);
        self.ctl.silent_presses.contains(&stop_ms)
            && unread
            && self.now < stop_ms.saturating_add(gs_period_ms)
    }

    /// A console frame: a typed `ConsoleCommand` shape (design D1), `$SC` volatile and
    /// within the installer maximum.
    fn check_console_frame(&self, body: &str) {
        let tokens: Vec<&str> = body.split(' ').collect();
        let name = tokens[0];
        let allowed = name.starts_with('G')
            || matches!(name, "FS" | "FE" | "FD" | "FR" | "FP" | "FB")
            || (name == "SC" && tokens.len() == 3 && tokens[2] == "V");
        assert!(allowed, "console frame {body} outside the typed commands");
        assert!(
            !(matches!(name, "FE" | "FD" | "FR") && self.hold_in_force()),
            "console {body} at {} during the update hold {:?}",
            self.now,
            self.update_hold
        );
        assert!(
            name != "FE" || !self.badges.missing(),
            "console {body} at {} without a badge",
            self.now
        );
        if name == "SC" {
            let n: u32 = tokens[1].parse().unwrap();
            assert!(
                n * 1000 <= self.installer_max_ma,
                "console {body} above the installer maximum at {}",
                self.now
            );
            // Ground truth: the cable plugged in (design D5 ceiling).
            if let Some(cable_a) = self.ctl.pp_cable_a {
                assert!(
                    n <= u32::from(cable_a),
                    "console {body} above the {cable_a} A cable at {}",
                    self.now
                );
            }
        }
    }

    /// The gates and the frames say nothing of a controller that did not follow: a `$FS` lost, or a
    /// wake after it. The time starts again on a line that loses frames, or while the link is not up.
    fn check_stopped(&mut self) {
        if !self.stops || !matches!(self.ctl.state, 0x02 | 0x03) {
            self.draws_since_ms = None;
            return;
        }
        let good_line = !self.ctl.mute
            && self.noise.is_empty()
            && self.ctl.pending_overrides() == 0
            && self.health() == Health::Up;
        let state = self.ch.state(self.now);
        let nothing = decision::shown(&self.ch, self.now) == decision::Decides::Nothing;
        let caps_ma = [Some(self.current_bound_ma()), self.grid_cap_ma()];
        let must_stop = self.mode_off
            || nothing
            || state.requested == ControllerTarget::Pause
            || caps_ma.into_iter().flatten().any(|ma| ma < MIN_LIMIT_MA)
            || self.user_pause_truth().is_some();
        if !good_line || !must_stop {
            self.draws_since_ms = None;
            return;
        }
        let since_ms = *self.draws_since_ms.get_or_insert(self.now);
        assert!(
            self.now - since_ms <= STOP_MS,
            "still in {:#04x} at {}, to stop since {since_ms}: {state:?}",
            self.ctl.state,
            self.now
        );
    }

    /// After a reboot that Nova learned of, the controller is within every cap (module documentation).
    fn check_resent_corrected(&mut self) {
        // Another reboot since: it is judged once Nova has learned of it.
        if self.waits_after_a_lost_frame() || self.boot_to_judge != Some(self.ctl.boots) {
            return;
        }
        self.boot_to_judge = None;
        let cap = self.allowed_ma();
        assert!(
            u32::from(self.ctl.capacity_a) * 1000 <= cap.max(MIN_LIMIT_MA),
            "{} A left at {} after a reboot, cap {cap} mA",
            self.ctl.capacity_a,
            self.now
        );
        assert!(
            cap >= MIN_LIMIT_MA || !matches!(self.ctl.state, 0x02 | 0x03),
            "awake at {} after a reboot, cap {cap} mA",
            self.now
        );
    }

    /// The last frame got no answer, and the next one is not due yet: it leaves at the reply timeout,
    /// or a probe period later once the link is down.
    fn waits_after_a_lost_frame(&self) -> bool {
        let link = self.ch.link();
        let mut wait_ms = u64::from(link.config().reply_timeout_ms);
        if link.health() == Health::Down {
            wait_ms += u64::from(link.config().probe_period_ms);
        }
        let sent_ms = self.sent.last().map_or(0, |s| s.at_ms);
        self.unanswered && self.now < sent_ms.saturating_add(wait_ms)
    }

    /// The latest state change is a reboot, after Nova's latest reading.
    pub fn reboot_unread(&self) -> bool {
        let read = self.ch.link().snapshot().state;
        self.ctl.transitions.last().is_some_and(|t| {
            t.cause == Cause::Boot && read.is_none_or(|r| r.observed_at_ms <= t.at_ms)
        })
    }

    /// The controller moves by itself after a boot that Nova has not read yet: on the wire that may
    /// only repeat the last reading, so the oracle cannot tell what Nova may know. Nova reads the boot
    /// first, and no more: the press then comes with the resync just done, not seconds later.
    pub fn read_the_boot(&mut self) {
        // Counted: the clock of the harness stops at its end.
        for _ in self.now..self.unread_boot_until_ms {
            if !self.reboot_unread() {
                return;
            }
            self.advance(1);
        }
    }

    /// The lowest of all caps: installer maximum, user limits, controller, load shedding, sun.
    fn allowed_ma(&self) -> u32 {
        let grid_ma = self.grid_cap_ma().unwrap_or(u32::MAX);
        self.current_bound_ma().min(grid_ma)
    }

    /// The current set in the controller, 6 A at least, whatever Nova knows of it.
    fn check_set_current(&self, body: &str) {
        let allowed_ma = self.allowed_ma().max(MIN_LIMIT_MA);
        assert!(
            u32::from(self.ctl.capacity_a) * 1000 <= allowed_ma,
            "{body} at {} with {} A set, {allowed_ma} mA allowed",
            self.now,
            self.ctl.capacity_a
        );
    }

    fn check_wake_caps(&self, body: &str) {
        assert!(
            !self.limit.reached(),
            "{body} at {} with the session limit reached",
            self.now
        );
        assert!(
            self.allowed_ma() >= MIN_LIMIT_MA,
            "{body} at {} during a load shedding or a solar pause, or with no current allowed",
            self.now
        );
        // `$SB` starts a charge in 0x00 too, so a reset that Nova has not read excuses nothing
        // (design D4c); `$FE` wakes a sleeping or disabled controller, and starts nothing under the
        // lock.
        let starts = match body {
            "SB" => self.ctl.boot_locked,
            _ => matches!(self.ctl.state, 0xFE | 0xFF) && !self.ctl.boot_locked,
        };
        if starts {
            self.check_set_current(body);
        }
    }

    pub fn check_frame(&mut self, body: &str) {
        let tokens: Vec<&str> = body.split(' ').collect();
        let name = tokens[0];
        match name {
            "FE" => {
                self.cov.fe = true;
                self.cov.fe_after_handover |= self.cov.handover_applied;
                let unexplained = self.unexplained_sleep().is_some();
                self.cov.fe_after_unexplained |= unexplained;
                self.cov.fe_solar |= self.solar_cap_ma().is_some();
                self.cov.fe_solar_after_unexplained |= unexplained && self.solar_cap_ma().is_some();
            }
            "FS" => {
                let read = self.ch.link().snapshot().state.map(|o| o.value);
                self.cov.fs_after_unseen_closure |=
                    read == Some(0x00) && matches!(self.ctl.state, 0x02 | 0x03) && !self.ctl.mute;
            }
            "SB" => {
                self.cov.sb = true;
                // Run in the boot-lock loop right after `$AB`, before Nova's post-boot
                // re-send and resync (rapi-link D8; safety review of the boot report). Unseen
                // too: that controller did not answer the `$SC` before it (design D4c).
                assert!(
                    !self.ctl.in_post(),
                    "SB at {} during the controller's POST",
                    self.now
                );
            }
            _ => {}
        }
        let persistent = is_installer_body(body);
        assert!(
            !persistent || self.installer_writes,
            "{body} without a grant"
        );
        if persistent {
            return;
        }
        assert!(
            !matches!(name, "FD" | "Z0" | "SK"),
            "forbidden frame {body}"
        );
        if name == "SC" {
            assert_eq!(tokens.get(2), Some(&"V"), "non-volatile {body}");
            let n: u32 = tokens[1].parse().unwrap();
            let bound = self.allowed_ma();
            if bound < MIN_LIMIT_MA {
                // Only the minimum: the reboot re-send, or the cap of a pause applied to a
                // controller above it (`m1-rapi-link-and-constraints` D3), never a run.
                let paused = matches!(
                    self.ch.link().target_in_force().map(|t| t.kind),
                    Some(TargetKind::Pause | TargetKind::PauseUnlock)
                );
                assert!(
                    n == 6 && (self.ch.link().health() != Health::Up || paused),
                    "{body} at {} with a bound of {bound} mA: Nova must pause",
                    self.now
                );
            } else {
                assert!(
                    n * 1000 <= bound,
                    "{body} above the ground-truth bound {bound} mA at {}",
                    self.now
                );
            }
        }
        if matches!(name, "FE" | "SB") {
            let unlock = self.is_unlock(name);
            if unlock {
                self.check_unlock();
            } else {
                assert!(!self.mode_off, "{body} while mode Off at {}", self.now);
                assert!(
                    !self.badges.missing(),
                    "{body} at {} without a permission",
                    self.now
                );
                assert!(
                    !self.start_is_missing(),
                    "{body} at {} without a start",
                    self.now
                );
                self.check_wake_caps(body);
            }
            assert!(
                !self.hold_in_force(),
                "{body} at {} during the update hold {:?}",
                self.now,
                self.update_hold
            );
            // With the oracles of `crash`, they judge the relay openings.
            let opened_ms = match self.crashes {
                None => self
                    .last_relay_open_ms()
                    .filter(|opened_ms| !self.ends_an_unseen_wake_of_the_previous_run(*opened_ms))
                    .unwrap_or(0),
                Some(_) => 0,
            };
            let window_from = opened_ms.max(self.nova_start_ms);
            // The window bounds relay closures: `$FE` only wakes a sleeping controller and
            // `$SB` only a locked one. A `$FE` to a controller that rebooted unseen into its
            // boot lock (the link detects it at its next reading) closes nothing: the
            // `$SB` it then needs is checked.
            let closes = if name == "FE" {
                self.ctl.state == 0xFE
            } else {
                self.ctl.boot_locked
            };
            assert!(
                !closes
                    || self.now.saturating_add(OFF_TOLERANCE_MS)
                        >= window_from.saturating_add(MIN_OFF_MS),
                "{body} at {} within the minimum off time from {window_from}",
                self.now
            );
            self.check_wake_after_crashes(body, closes, unlock);
            if let Some(since_ms) = self.user_pause_truth().filter(|_| !unlock) {
                assert!(
                    name == "SB" && self.sb_crosses_a_silent_press(since_ms),
                    "{body} at {} during the user pause of {since_ms}",
                    self.now
                );
            }
        }
    }
}

pub fn run_target(current_a: u8, start: Start) -> Option<TargetKind> {
    Some(TargetKind::Run { current_a, start })
}

pub fn requested_run(current_a: u8) -> ControllerTarget {
    ControllerTarget::Run { current_a }
}
