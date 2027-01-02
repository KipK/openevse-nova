//! Cross-core statics (change `m1-firmware-integration`, design D3), named as in the design table.
//! Only these cross between core 0 (network, storage) and core 1 (control); core-0-only state
//! lives with its owning task. `CS` is esp-hal's multi-core critical section (interrupts off plus
//! a cross-core spinlock): hold it for a copy, a slot update or a channel push, never across an
//! `.await` and never around a UART write.
//!
//! Who writes what: core 1 publishes `SNAPSHOT`, `EVENTS`, `CORE1_ALIVE`, `CONSOLE_DONE` and the
//! reply, config and submit wakes; core 0 pushes `DOORBELL`, `WALL_CLOCK`, `CONSOLE_REQ` and
//! `PUBLISH_REQ`, then raises `CORE1_WAKE`; its user commands go through `command_queue`;
//! `GRID_SETTINGS` and `SCREEN` are core 0's too, read by every turn with no wake; so is the cell of
//! the access by badge ([`take_rfid`]), with a wake for a tap and a stored change. `ENERGY_READ`
//! is written by both, each only in the states it owns (its doc). Nothing here survives a reboot: a
//! restart starts from the stored configuration.

use core::cell::{Cell, RefCell};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use api::energy::GuAnswer;
use api::installer::{Applier, Doorbell};
use api::queue::{Slots, Ticket};
use api::state::{ScheduleView, SheddingView, Snapshot, SolarView, VehicleView};
use config::{ConfigManager, RfidShare};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_time::Instant;
use evse_core::charger::{
    Event, LimitValue, RfidAccess, RfidInput, RfidPolicy, SessionLimitView, WakeOptions,
    reader_ready,
};
use evse_core::schedule::Schedule;
use evse_core::screen::Facts;
use evse_core::shedding::Settings as SheddingSettings;
use evse_core::solar::Settings as SolarSettings;
use rapi::link::{
    ConsoleOutcome, ConsoleRequest, Health, Observed, Screen, Snapshot as LinkSnapshot,
};

use crate::config_task::read_config;
use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::status_led;

/// The command reply slots, the factory-reset latch and the one installer command (both cores; its
/// own critical sections).
/// Named as in design D3; the slot count is the `const api::queue::SLOTS`, imported elsewhere as
/// `SLOT_COUNT` to keep the two apart.
pub static SLOTS: Slots = Slots::new();

/// One per reply slot, 1 -> 0: the command of this ticket was run or dropped, and the snapshot it
/// produced is published (latest wins). The ticket tells the slot's current handler apart from an
/// earlier one whose command core 1 dropped late (`command_path`, design D5).
pub static REPLY_WAKE: [Signal<CS, Ticket>; api::queue::SLOTS] =
    [const { Signal::new() }; api::queue::SLOTS];

/// The installer applier. Replaced at boot by the value built from the same `ConfigManager`
/// state as the `Charger` (`control::build`), before core 1 starts.
pub static APPLIER: Mutex<CS, RefCell<Applier>> = Mutex::new(RefCell::new(Applier::new(0, 1)));

/// Installer doorbell, 0 -> 1, depth 1: full means one already waits (re-rung after
/// `RESUBMIT_MS` while the value is pending).
pub static DOORBELL: Channel<CS, Doorbell, 1> = Channel::new();

/// Stored vehicle options, 0 -> 1. Only the latest successful store matters.
pub static WAKE_OPTIONS: Mutex<CS, Cell<Option<WakeOptions>>> = Mutex::new(Cell::new(None));

/// Latest SNTP sample, 0 -> 1: (monotonic ms at receive, Unix seconds). Latest wins.
pub static WALL_CLOCK: Signal<CS, (u64, u64)> = Signal::new();

/// Raised by core 0 for commands, installer limits, wake options, wall time and publish requests,
/// and by the flash owner before each flash operation (design D7).
pub static CORE1_WAKE: Signal<CS, ()> = Signal::new();

/// Latest published state, 1 -> 0, overwritten at least every `PUBLISH_PERIOD_MS`.
pub static SNAPSHOT: Mutex<CS, Cell<Option<Snapshot>>> = Mutex::new(Cell::new(None));

/// The per-input view of load shedding of the publish in `SNAPSHOT` (`m2-load-shedding` D10), beside
/// it so that a reader of the snapshot alone does not copy it. Written and read only under
/// `SNAPSHOT`'s lock ([`publish_state`], [`published_state`]), so the two are of one publish.
static SHEDDING_VIEW: Mutex<CS, Cell<SheddingView>> = Mutex::new(Cell::new(SheddingView::EMPTY));

/// What solar charging does, of the same publish (`m2-solar-divert` D10), as `SHEDDING_VIEW`.
static SOLAR_VIEW: Mutex<CS, Cell<SolarView>> = Mutex::new(Cell::new(SolarView::EMPTY));

/// What is stored with the snapshot's user settings and is not in the snapshot, so whoever
/// observes those takes it with them ([`published_user`]): settings read without it would say
/// "removed".
#[derive(Clone, Copy)]
pub struct UserExtra {
    /// `m2-session-limits` D6.
    pub session_limit: Option<SessionLimitView>,
    /// The start given to the connected car (`m5-manual-start` D7).
    pub start_given: bool,
    /// `Charger::settings_asked` (`m6-github-update` 2.7).
    pub settings_asked: bool,
}

/// The [`UserExtra`] of the same publish, as `SHEDDING_VIEW`.
static USER_EXTRA: Mutex<CS, Cell<UserExtra>> = Mutex::new(Cell::new(UserExtra {
    session_limit: None,
    start_given: false,
    settings_asked: false,
}));

/// What the schedule and the Boost do, of the same publish (`m2-schedule-boost` D9), as
/// `SHEDDING_VIEW`.
static SCHEDULE_VIEW: Mutex<CS, Cell<ScheduleView>> = Mutex::new(Cell::new(ScheduleView::EMPTY));

/// The values of the car, of the same publish (`m3-vehicle-data` D6), as `SHEDDING_VIEW`.
static VEHICLE_VIEW: Mutex<CS, Cell<VehicleView>> = Mutex::new(Cell::new(VehicleView::EMPTY));

/// The access by badge as users see it, of the same publish (`m4-rfid` D6), as `SHEDDING_VIEW`.
static ACCESS_VIEW: Mutex<CS, Cell<RfidAccess>> = Mutex::new(Cell::new(RfidAccess::Free));

/// Core 1: every part of one publish.
pub fn publish_state(
    snapshot: Snapshot,
    shedding: SheddingView,
    solar: SolarView,
    user: UserExtra,
    schedule: ScheduleView,
    vehicle: VehicleView,
    access: RfidAccess,
) {
    SNAPSHOT.lock(|s| {
        s.set(Some(snapshot));
        SHEDDING_VIEW.lock(|v| v.set(shedding));
        SOLAR_VIEW.lock(|v| v.set(solar));
        USER_EXTRA.lock(|v| v.set(user));
        SCHEDULE_VIEW.lock(|v| v.set(schedule));
        VEHICLE_VIEW.lock(|v| v.set(vehicle));
        ACCESS_VIEW.lock(|v| v.set(access));
    });
}

/// Every part of one publish, as core 0 reads it.
pub struct Published {
    pub snapshot: Snapshot,
    pub shedding: SheddingView,
    pub solar: SolarView,
    pub session_limit: Option<SessionLimitView>,
    pub schedule: ScheduleView,
    pub vehicle: VehicleView,
    pub access: RfidAccess,
}

/// Core 0: what the state document is rendered from; `None` before the first publish.
pub fn published_state() -> Option<Published> {
    SNAPSHOT.lock(|s| {
        let snapshot = s.get()?;
        Some(Published {
            snapshot,
            shedding: SHEDDING_VIEW.lock(Cell::get),
            solar: SOLAR_VIEW.lock(Cell::get),
            session_limit: USER_EXTRA.lock(Cell::get).session_limit,
            schedule: SCHEDULE_VIEW.lock(Cell::get),
            vehicle: VEHICLE_VIEW.lock(Cell::get),
            access: ACCESS_VIEW.lock(Cell::get),
        })
    })
}

/// Core 0: what the status LEDs and the controller's text are made from, of one publish: the
/// facts of the state, the schedule with its Boost, the access by badge and `read_at_ms`; `None`
/// before the first.
pub fn published_facts() -> Option<(Facts, ScheduleView, RfidAccess, u64)> {
    SNAPSHOT.lock(|s| {
        s.get().map(|s| {
            (
                Facts::of(&s.state),
                SCHEDULE_VIEW.lock(Cell::get),
                ACCESS_VIEW.lock(Cell::get),
                s.read_at_ms,
            )
        })
    })
}

/// The screen wanted on the controller's display and the time it was made, 0 -> 1
/// (`m4-controller-display` D7): written by the `led` task at every tick, read by every control
/// turn, which judges its age (`evse_core::screen::in_force`). `None` before the first. Each side
/// holds it for the copy only.
pub static SCREEN: Mutex<CS, Cell<Option<(Screen, u64)>>> = Mutex::new(Cell::new(None));

/// Core 0: the latest snapshot with the [`UserExtra`] of the same publish, for the observers of
/// the user settings (the `config` task and the restart wait); `None` before the first publish.
pub fn published_user() -> Option<(Snapshot, UserExtra)> {
    SNAPSHOT.lock(|s| {
        let snapshot = s.get()?;
        Some((snapshot, USER_EXTRA.lock(Cell::get)))
    })
}

/// Core 0: the kind of the session limit in the latest publish, for a command that removes only a
/// limit of its own kind (`m3-mqtt-discovery` D4).
pub fn published_session_limit() -> Option<LimitValue> {
    USER_EXTRA
        .lock(Cell::get)
        .session_limit
        .map(|view| view.limit.value)
}

/// The load shedding and solar settings, 0 -> 1 (`m2-load-shedding` D8, `m2-solar-divert` D7): a
/// level that core 1 reads at the start of every turn. One cell, written and read whole: the two
/// share the refresh delay, so core 1 never judges a reading with one from before a store and one
/// from after it. Its initial value is "shedding settings lost" (enabled with no limit), so
/// shedding is never silently off, and the solar option off; it is then written with stored
/// settings only ([`store_grid_settings`]).
pub static GRID_SETTINGS: Mutex<CS, Cell<(SheddingSettings, SolarSettings)>> = Mutex::new(
    Cell::new((SheddingSettings::UNREADABLE, SolarSettings::DEFAULT)),
);

/// The stored settings into [`GRID_SETTINGS`]: at boot before core 1 starts (`control::build`),
/// then on `SheddingStored` and `SolarStored` (the `config` task).
pub fn store_grid_settings(config: &ConfigManager) {
    let settings = (config.shedding(), config.solar());
    GRID_SETTINGS.lock(|s| s.set(settings));
}

/// The schedule, 0 -> 1 (`m2-schedule-boost` D8): a level that core 1 reads at the start of every
/// turn and before every command, so that a command sent after a `PUT` was answered finds what it
/// stored. `None` only before `control::build`, which fills it before core 1 starts. With it,
/// whether it was stored since core 1 last took it.
static SCHEDULE: Mutex<CS, Cell<(Option<Schedule>, bool)>> = Mutex::new(Cell::new((None, false)));

/// The manager's schedule into [`SCHEDULE`]: at boot (`control::build`), then on every accepted
/// `PUT` (`schedule_path`). A factory reset clears the manager's and restarts: not followed here.
pub fn store_schedule(config: &ConfigManager) {
    let schedule = *config.schedule();
    SCHEDULE.lock(|s| s.set((Some(schedule), true)));
}

/// Core 1: the schedule level, and whether it was stored since the last call.
pub fn take_schedule() -> (Option<Schedule>, bool) {
    SCHEDULE.lock(|s| {
        let (schedule, stored) = s.get();
        s.set((schedule, false));
        (schedule, stored)
    })
}

/// The access by badge, 0 -> 1 (`m4-rfid` D7): what `Charger::observe_rfid` is given. The policy
/// is written after a successful store only, the last poll and the tap by the reader task. Before
/// `control::build` published the stored record: access required, no reader.
static RFID: Mutex<CS, Cell<RfidShare>> = Mutex::new(Cell::new(RfidShare::CLOSED));

/// One method of the shared [`RfidShare`], under its lock.
fn with_rfid<R>(f: impl FnOnce(&mut RfidShare) -> R) -> R {
    RFID.lock(|cell| {
        let mut share = cell.get();
        let result = f(&mut share);
        cell.set(share);
        result
    })
}

/// Core 0 (and boot, before core 1 starts): the policy in force and the places emptied since the
/// last call ([`RfidShare::publish`]).
pub fn publish_rfid(policy: RfidPolicy, revoked: u16) {
    with_rfid(|share| share.publish(policy, revoked));
    CORE1_WAKE.signal(());
}

/// Core 1: the cell for this control turn, its revoked places and tap taken.
pub fn take_rfid() -> RfidInput {
    with_rfid(RfidShare::take)
}

/// When a badge that no stored one matches was last presented, ms of the common clock: what the
/// display and the page say for a while (`m4-rfid` 3.4, 3.6). `None` once a known one was.
pub static UNKNOWN_BADGE_AT: Mutex<CS, Cell<Option<u64>>> = Mutex::new(Cell::new(None));

/// Core 0: the reader works at `now_ms`, by the rule of both cores.
pub fn rfid_reader_ready(now_ms: u64) -> bool {
    reader_ready(with_rfid(|share| share.polled_at_ms()), now_ms)
}

/// Core 0, the reader task: a poll of the reader completed, with a badge or not.
pub fn rfid_polled() {
    let now = Instant::now().as_millis();
    with_rfid(|share| share.polled(now));
}

/// Core 0, the reader task: a badge was presented, outside a scan. `false`: no stored badge has this
/// number, nothing is shared with core 1. Matched and shared with no `.await` in between, so the
/// place is that of the list in force. With access required, any badge wakes the lights.
pub fn rfid_tap(number: &[u8]) -> bool {
    let Some((slot, required)) = read_config(|c| (c.rfid().slot_of(number), c.rfid().required()))
    else {
        return false;
    };
    let now = Instant::now().as_millis();
    if required {
        status_led::WAKE.store(true, Ordering::Relaxed);
    }
    let Some(slot) = slot else {
        UNKNOWN_BADGE_AT.lock(|at| at.set(Some(now)));
        return false;
    };
    UNKNOWN_BADGE_AT.lock(|at| at.set(None));
    with_rfid(|share| share.tap(slot, now));
    CORE1_WAKE.signal(());
    true
}

/// Core 0: a scan for a new badge starts. The caller sets the scan's state and calls this with no
/// `.await` in between: a tap still waiting for core 1 can then only stop, and the badges of the
/// scan are not shared at all.
pub fn rfid_scan_started() {
    with_rfid(RfidShare::scan_started);
}

/// A new `SNAPSHOT` for the `config` task (latest wins).
pub static SNAPSHOT_TO_CONFIG: Signal<CS, ()> = Signal::new();

/// The restart path asks core 1 for a publish now (design D5); core 1 clears it with `swap(false)`
/// so a request raised during a publish is not lost.
pub static PUBLISH_REQ: AtomicBool = AtomicBool::new(false);

/// The final vehicle check of a foreign firmware switch asks core 1 for a `$GS` now (change
/// `m1-ota`, design D5), and so does a reset from the board (`button`), by raising this request number
/// (core 0 only). One at a time: neither starts while the other runs (`Slots`). Core 1 serves each new
/// number once: it reads `Link::status_sends`, calls `Charger::request_status_now`, writes
/// [`STATUS_READING`] on every turn for [`STATUS_WATCH_MS`], and sets
/// [`StatusReading::answered`] to the number once a reply answers a `$GS` sent after that point
/// (a `$GS` sent in the same millisecond just before the request never counts).
pub static STATUS_REQ: AtomicU32 = AtomicU32::new(0);

/// How long core 1 writes [`STATUS_READING`] on every turn after a [`STATUS_REQ`]: the 1000 ms
/// the check waits, plus margin.
pub const STATUS_WATCH_MS: u64 = 1500;

/// The link's latest controller state reading, 1 -> 0 (`m1-ota` D5): written with every publish
/// and, after a [`STATUS_REQ`], on every turn. Read by the foreign-image checks and the reset from
/// the board.
pub static STATUS_READING: Mutex<CS, Cell<Option<StatusReading>>> = Mutex::new(Cell::new(None));

/// What the foreign-image rule reads of the link (`api::firmware_update::vehicle_check`): the
/// `$GS`/`$AT` state and vflags with their receive times, the send time of the `$GS` last
/// answered, the link's health, and the staleness bound of a status reading.
#[derive(Clone, Copy, Debug)]
pub struct StatusReading {
    pub state: Option<Observed<u8>>,
    pub vflags: Option<Observed<u16>>,
    pub status_sent_at_ms: Option<u64>,
    pub health: Health,
    pub max_age_ms: u64,
    /// The last [`STATUS_REQ`] number whose `$GS` this reading's link has a reply to (0: none).
    pub answered: u32,
    /// `rapi::link::Snapshot::heard`.
    pub heard: bool,
}

impl StatusReading {
    /// The fields the rule reads, in the link's own snapshot type (every other field empty).
    /// `switching_off` is not carried: a `$FD` goes out only after a reading that shows the vehicle,
    /// and then 0xFF, which both refuse by themselves.
    // Not inlined: it builds a whole `Snapshot` and has several callers (m1-ota task 4.1).
    #[inline(never)]
    pub fn link_snapshot(&self) -> LinkSnapshot {
        LinkSnapshot {
            state: self.state,
            vflags: self.vflags,
            status_sent_at_ms: self.status_sent_at_ms,
            heard: self.heard,
            ..LinkSnapshot::default()
        }
    }
}

/// The latest [`STATUS_READING`], or one that every check refuses (link down, no reading).
pub fn status_reading() -> StatusReading {
    STATUS_READING.lock(|r| r.get()).unwrap_or(StatusReading {
        state: None,
        vflags: None,
        status_sent_at_ms: None,
        health: Health::Down,
        max_age_ms: 0,
        answered: 0,
        heard: true, // not known yet
    })
}

/// `read_at_ms` (low 32 bits) of the last snapshot the `config` task took, set even when the
/// manager ignores it (core 0 only; the restart wait, design D5).
pub static CONFIG_OBSERVED_AT: AtomicU32 = AtomicU32::new(0);

/// `Applier::run` happened on core 1 (applied or dropped), or the `config` task delivered a
/// verdict that leaves an apply pending (core 0): the `installer_submit` task polls again.
pub static SUBMIT_WAKE: Signal<CS, ()> = Signal::new();

/// Debug-console commands, 0 -> 1 (`m1-debug-console` design D5): depth 1, full means one is
/// waiting for core 1 (503 `busy`). Pushed only by the handler that holds the console busy slot
/// (`console_path`), then `CORE1_WAKE`. Core 1 takes it in the console step of the turn and drops a
/// request it takes at or after its `send_by_ms` (`expired`), so a request left here by a stalled
/// core 1 is never sent late.
pub static CONSOLE_REQ: Channel<CS, ConsoleRequest, 1> = Channel::new();

/// The outcome of a console command, 1 -> 0, latest wins; it carries the request id. Outcomes
/// come in request order (one pending in the link, depth-1 channel), so a newer one can only
/// replace an outcome whose handler has already given up. At most one handler waits on it: the
/// busy slot is freed only after its holder's last poll of this signal (or when that handler is
/// dropped), so an outcome it takes is its own or one nobody waits for, which it skips
/// (`console_path` module doc).
pub static CONSOLE_DONE: Signal<CS, ConsoleOutcome> = Signal::new();

/// The `$GU` read slot (`m2-phases-energy-meter` D8), both cores: one read at a time. Core 0
/// (`energy_path`) moves it from free or an abandoned answer to `Asked`, then raises `CORE1_WAKE`,
/// and takes its own `Done`; core 1 (`control.rs`) moves `Asked` to `Pending` (or `Done` when the
/// link refuses it) and `Pending` to `Done`, stamping the answer when it takes it from the link.
/// The link ends every read it accepted (an answer, its tries, or a link loss), so `Pending`
/// never stays.
pub static ENERGY_READ: Mutex<CS, Cell<Option<EnergyRead>>> = Mutex::new(Cell::new(None));

/// One request in [`ENERGY_READ`]: its id, until when its handler may take the answer
/// (`api::energy::BOUND_MS` after the request), and where it is.
#[derive(Clone, Copy, Debug)]
pub struct EnergyRead {
    pub id: u32,
    pub until_ms: u64,
    pub step: EnergyStep,
}

#[derive(Clone, Copy, Debug)]
pub enum EnergyStep {
    /// Core 0 asked; core 1 has not handed it to the link yet.
    Asked,
    /// The link holds it.
    Pending,
    /// The answer, stamped on core 1 when taken from the link: on the clock of the snapshots'
    /// `read_at_ms`, never earlier than the reply itself.
    Done(GuAnswer),
}

/// The latest MQTT reading per quantity with its rev (`m2-mqtt-client` D4, I3): RAM only, readable
/// from either core, written by the `mqtt` task through `api::mqtt::dispatch::dispatch` and cleared by
/// the settings applier (`mqtt::completed`). `m2-meter-input` reads it unchanged.
pub static MQTT_READINGS: api::mqtt::dispatch::ReadingCells =
    api::mqtt::dispatch::ReadingCells::new();

/// Charger events, 1 -> 0. Full: the event is dropped (clients see a `seq` gap).
pub static EVENTS: Channel<CS, Event, 16> = Channel::new();

/// Completed control turns (wraps). Read by the supervisor (watchdog feed) and the flash owner.
pub static CORE1_ALIVE: AtomicU32 = AtomicU32::new(0);

/// Worst-case figures of the control turn for `GET /debug/stats` (`hooks.rs`, task 5.2). The worst
/// RAPI round trip is measured by `control.rs` through `Link::in_flight_sent_at_ms` and lives in
/// `hooks.rs` with the other figures that are not control-turn timings.
#[cfg(feature = "test-hooks")]
pub mod control_stats {
    use core::sync::atomic::AtomicU32;

    /// Longest `Slots::run` call (critical section held), microseconds.
    pub static WORST_SLOTS_RUN_US: AtomicU32 = AtomicU32::new(0);
    /// Longest `Applier::run` call (applier lock held), microseconds.
    pub static WORST_APPLIER_RUN_US: AtomicU32 = AtomicU32::new(0);
    /// Longest gap between two consecutive RAPI frames written, milliseconds.
    pub static WORST_RAPI_GAP_MS: AtomicU32 = AtomicU32::new(0);

    /// Per reply slot, the low 32 bits of the microsecond clock (task 5.4, cross-core wake latency):
    /// when core 1 finished `Slots::run` for the slot's latest command, and when it raised the
    /// slot's `REPLY_WAKE` after the publish. Written on core 1 before the signal, read by the
    /// handler on core 0 after its own wake, so a reader only sees the stamps of its own ticket.
    pub static RUN_AT_US: [AtomicU32; api::queue::SLOTS] =
        [const { AtomicU32::new(0) }; api::queue::SLOTS];
    pub static SIGNAL_AT_US: [AtomicU32; api::queue::SLOTS] =
        [const { AtomicU32::new(0) }; api::queue::SLOTS];
}
