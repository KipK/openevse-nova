//! Per-client WebSocket session logic of `/api/v1/events` (design D7): no I/O, no allocator.
//! The glue owns the socket and the clock; it feeds charger events and snapshots in and sends
//! the frames that [`Session::poll`] renders into its buffer.
//!
//! States are rendered with [`state_doc`] at the time they are sent, never when queued, so a
//! stalled core shows as unknown and stale over the stream exactly as over `GET /state`.
//! Events are queued as the small `Copy` charger events and rendered when sent.
//!
//! **Polling contract.** The glue polls every session on its own timer, at least every
//! [`POLL_PERIOD_MS`], and also after each event; it never waits for core 1 to publish. A
//! stalled core publishes nothing and emits no events, and the only thing that turns the
//! stream to unknown and stale is a poll with the old snapshot. With that timer the worst case
//! is `read_at + SNAPSHOT_MAX_AGE_MS + STATE_MIN_INTERVAL_MS + POLL_PERIOD_MS`.
//!
//! **Ownership.** A [`Hub`] belongs to one executor context (it is not `Sync`); tasks of that
//! executor share it by reference. A [`Client`] frees its slot when dropped, on every exit
//! path including a cancelled connection task, so a leaked slot cannot end in a permanent 503.
//!
//! **Fan-out.** [`Hub::push_event`] is the only fan-out: a slow client shows as its own queue
//! overflowing (then a resync state). Events lost before the hub, on the channel from core 1,
//! show as a `seq` gap, answered by a state within 1000 ms. The glue must not add a second
//! per-client fan-out; it should wake each client after `push_event` (e.g. a signal) so events
//! do not wait for the poll timer.

use config::clock::ClockStatus;
use config::{PinStatus, Warnings};
use core::cell::RefCell;
use evse_core::charger::{
    ButtonAction, ChargerState, ControllerFault, Event, EventKind, Value, Warning,
};
use evse_core::constraints::Gates;

use heapless::{Deque, Vec};
use rapi::link::SafetyCheck;
use serde::Serialize;

use crate::error::ApiError;
use crate::render::{gate_name, BufferFull, GATE_COUNT, STATE_BUF};
use crate::revision::Digest;
use crate::state::{
    cap_name, link_name, mode_name, state_doc, status, FirmwareProgress, InfoDoc, Snapshot,
    StateContext, StateDoc, StatusDoc, TemporaryDoc, SNAPSHOT_MAX_AGE_MS,
};

/// The glue polls each session at least this often (see the module documentation).
pub const POLL_PERIOD_MS: u64 = 500;
const _: () = assert!(
    POLL_PERIOD_MS <= 500,
    "design D7: a stalled core is shown within 2500 ms"
);
/// At most this many long-lived clients at once (design D7; `m1-web-ui` D19: Home Assistant and
/// three viewers).
pub const MAX_CLIENTS: usize = 4;
/// At most this many of them through the access point, which has few connections (2 on the
/// device): one always stays free for commands (spec `http-server` "Commands always find a
/// connection"). The glue checks this against its own connection count.
pub const MAX_AP_CLIENTS: usize = 1;

/// The network a client came through; the access point's clients are capped apart
/// ([`MAX_AP_CLIENTS`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interface {
    Station,
    AccessPoint,
}
/// Messages queued per client before the queue is cleared and a resync state follows.
pub const QUEUE_LEN: usize = 8;
/// A state follows a change no sooner than this after the previous state (the first state and
/// a resync are exempt: they answer a connection or an overflow).
pub const STATE_MIN_INTERVAL_MS: u64 = 1000;
/// A state is sent at least this often, changed or not (`m1-web-ui` A7: the UI treats a longer
/// silence as a lost connection).
pub const STATE_MAX_INTERVAL_MS: u64 = 5_000;
/// The session renders the information document, and sends it if it changed, no more often
/// than this (`m1-web-ui` A11). Nothing signals a change: the session finds it by comparing.
pub const INFO_MIN_INTERVAL_MS: u64 = 5_000;
/// A client frame with a longer payload closes the connection.
pub const MAX_CLIENT_FRAME: usize = 125;
/// Close status of that closure (RFC 6455 "message too big").
pub const CLOSE_TOO_BIG: u16 = 1009;
/// Buffer for any frame: the worst-case state document plus the envelope
/// `{"type":"state","seq":4294967295,"resync":false,"state":}`. The `info` frame is far smaller
/// (a test renders its worst case).
pub const FRAME_BUF: usize = STATE_BUF + 80;

/// What to do with a frame received from a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientAction {
    /// Text and binary frames are ignored; ping and close are the transport's.
    Ignore,
    /// Close the socket with [`CLOSE_TOO_BIG`].
    Close,
}

pub fn client_frame(payload_len: usize) -> ClientAction {
    if payload_len > MAX_CLIENT_FRAME {
        ClientAction::Close
    } else {
        ClientAction::Ignore
    }
}

/// What a client sees of the state, minus the countdowns that change every millisecond: a
/// state is due when this differs from the one last sent.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Shown {
    state: ChargerState,
    installer_max_ma: u32,
    /// The snapshot is too old to be shown as current (core 1 stalled): measurements stale,
    /// status unknown.
    outdated: bool,
    pin_status: PinStatus,
    commissioned: bool,
    warnings: Warnings,
    clock_jumped: bool,
    storage_read_only: bool,
    last_update_failed: bool,
    clock_synced: bool,
    firmware_update: Option<FirmwareProgress>,
    /// The installer resource revisions are shown values: a change of either is a state change.
    limits_rev: u32,
    system_rev: u32,
}

fn untimed<T>(v: Option<Value<T>>) -> Option<Value<T>> {
    v.map(|v| Value {
        observed_at_ms: 0,
        ..v
    })
}

fn shown(snapshot: &Snapshot, now_ms: u64, ctx: &StateContext) -> Shown {
    let mut state = snapshot.state;
    // The observation times move on every reading; only values and staleness are shown.
    state.controller_capacity_ma = untimed(state.controller_capacity_ma);
    state.measured_current_ma = untimed(state.measured_current_ma);
    state.voltage_mv = untimed(state.voltage_mv);
    state.session_energy_wh = untimed(state.session_energy_wh);
    state.charge_time_s = untimed(state.charge_time_s);
    state.lifetime_energy_wh = untimed(state.lifetime_energy_wh);
    state.temperature_dc = untimed(state.temperature_dc);
    Shown {
        state,
        installer_max_ma: snapshot.installer_max_ma,
        outdated: now_ms.saturating_sub(snapshot.read_at_ms) > SNAPSHOT_MAX_AGE_MS,
        pin_status: ctx.pin_status,
        commissioned: ctx.commissioned,
        warnings: ctx.warnings,
        clock_jumped: ctx.clock_jumped,
        storage_read_only: ctx.storage_read_only,
        last_update_failed: ctx.last_update_failed,
        clock_synced: matches!(ctx.clock, ClockStatus::Synced { .. }),
        firmware_update: ctx.firmware_update,
        limits_rev: ctx.limits_rev,
        system_rev: ctx.system_rev,
    }
}

/// One client's session. A new session sends a state first (a reconnect after a restart is the
/// same thing).
pub struct Session {
    queue: Deque<Event, QUEUE_LEN>,
    /// The next message is a state; `resync` says whether it follows a cleared queue.
    state_first: bool,
    resync: bool,
    /// A seq gap was seen: a state is due even if nothing else changed.
    gap: bool,
    last_event_seq: Option<u32>,
    last_state_ms: u64,
    last_shown: Option<Shown>,
    /// The first `info` of the connection is still to be sent (right after the first state).
    info_first: bool,
    /// When the information document was last rendered and compared, and its digest then (a
    /// collision would hold one change back until the next, never send a wrong document).
    last_info_ms: u64,
    last_info_hash: u64,
}

impl Session {
    pub fn new() -> Session {
        Session {
            queue: Deque::new(),
            state_first: true,
            resync: false,
            gap: false,
            last_event_seq: None,
            last_state_ms: 0,
            last_shown: None,
            info_first: true,
            last_info_ms: 0,
            last_info_hash: 0,
        }
    }

    /// The charger emitted `event`. A full queue is cleared instead of growing, and the next
    /// message is a `resync` state (design D7).
    pub fn push_event(&mut self, event: Event) {
        if self
            .last_event_seq
            .is_some_and(|last| event.seq != last.wrapping_add(1))
        {
            self.gap = true;
        }
        self.last_event_seq = Some(event.seq);
        if self.queue.push_back(event).is_err() {
            self.lagged();
        }
    }

    /// This client missed fan-out items (a lagging subscriber): drop what is queued and send
    /// a `resync` state before any further event.
    pub fn lagged(&mut self) {
        self.queue.clear();
        self.state_first = true;
        self.resync = true;
    }

    /// Renders the next message into `buf` and returns its length, or `None` when there is
    /// nothing to send at `now_ms`. Call again until `None`, after each event and on a timer of
    /// at most [`POLL_PERIOD_MS`] that does not depend on core 1 publishing: a stalled core
    /// is shown as unknown only by polling its old snapshot. Order (`m1-web-ui` D16): a pending
    /// first or resync state; the first `info` of the connection; queued events; a state that
    /// changed (at most one per [`STATE_MIN_INTERVAL_MS`]) or is [`STATE_MAX_INTERVAL_MS`] old;
    /// an `info` that changed (checked at most once per [`INFO_MIN_INTERVAL_MS`]). A state
    /// therefore never waits behind an `info`, and an `info` never goes out before the state it
    /// follows.
    ///
    /// `info` builds the information document and is called only when the session renders it
    /// (the first one of the connection, then at most once per [`INFO_MIN_INTERVAL_MS`]), so a
    /// caller that polls twice a second pays for it once per 5 s per client.
    pub fn poll<'i>(
        &mut self,
        now_ms: u64,
        snapshot: &Snapshot,
        ctx: &StateContext,
        info: impl FnOnce() -> InfoDoc<'i>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, BufferFull> {
        if self.state_first {
            let resync = self.resync;
            return self
                .send_state(now_ms, snapshot, ctx, resync, buf)
                .map(Some);
        }
        if self.info_first {
            // Cleared before the render: an `info` that does not fit is skipped (the next check is
            // one interval away) instead of failing every later poll and silencing the stream.
            self.info_first = false;
            self.last_info_ms = now_ms;
            let len = self.render_info(&info(), buf)?;
            self.last_info_hash = Digest::of(&buf[..len]);
            return Ok(Some(len));
        }
        if let Some(event) = self.queue.front() {
            return match render_event(event, now_ms, buf) {
                Ok(len) => {
                    self.queue.pop_front();
                    Ok(Some(len))
                }
                Err(e) => {
                    // Never lose an event silently: the client resyncs instead.
                    self.lagged();
                    Err(e)
                }
            };
        }
        let since = now_ms.saturating_sub(self.last_state_ms);
        let changed = self.gap || self.last_shown != Some(shown(snapshot, now_ms, ctx));
        if (changed && since >= STATE_MIN_INTERVAL_MS) || since >= STATE_MAX_INTERVAL_MS {
            return self.send_state(now_ms, snapshot, ctx, false, buf).map(Some);
        }
        if now_ms.saturating_sub(self.last_info_ms) >= INFO_MIN_INTERVAL_MS {
            // Checked now, changed or not: the next check is one interval away.
            self.last_info_ms = now_ms;
            let len = self.render_info(&info(), buf)?;
            let hash = Digest::of(&buf[..len]);
            if hash != self.last_info_hash {
                self.last_info_hash = hash;
                return Ok(Some(len));
            }
        }
        Ok(None)
    }

    fn render_info(&self, info: &InfoDoc<'_>, buf: &mut [u8]) -> Result<usize, BufferFull> {
        serde_json_core::to_slice(&InfoFrame { kind: "info", info }, buf).map_err(|_| BufferFull)
    }

    fn send_state(
        &mut self,
        now_ms: u64,
        snapshot: &Snapshot,
        ctx: &StateContext,
        resync: bool,
        buf: &mut [u8],
    ) -> Result<usize, BufferFull> {
        let frame = StateFrame {
            kind: "state",
            seq: snapshot.state.seq,
            resync,
            state: state_doc(snapshot, now_ms, ctx),
        };
        let len = serde_json_core::to_slice(&frame, buf).map_err(|_| BufferFull)?;
        self.state_first = false;
        self.resync = false;
        self.gap = false;
        self.last_state_ms = now_ms;
        self.last_shown = Some(shown(snapshot, now_ms, ctx));
        Ok(len)
    }
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

/// The sessions of up to [`MAX_CLIENTS`] clients.
pub struct Hub {
    slots: RefCell<[Option<(Interface, Occupant)>; MAX_CLIENTS]>,
}

/// What holds a slot: a WebSocket client, or a firmware upload (`m1-ota` D4), which takes one of
/// the same long-lived connection slots and has no session.
// No allocator to box the session into; the hub holds a fixed array of these.
#[allow(clippy::large_enum_variant)]
enum Occupant {
    Client(Session),
    Upload,
}

/// Bytes of one hub slot, an `Option<(Interface, Occupant)>`: the hub allocates `MAX_CLIENTS` of
/// them at once, at boot (`m1-web-ui` F41, D19). A test asserts its upper bound.
pub const SLOT_BYTES: usize = core::mem::size_of::<Option<(Interface, Occupant)>>();

/// An admitted client. Dropping it frees its slot.
pub struct Client<'a> {
    hub: &'a Hub,
    slot: usize,
}

impl Hub {
    pub const fn new() -> Hub {
        Hub {
            slots: RefCell::new([const { None }; MAX_CLIENTS]),
        }
    }

    /// A WebSocket upgrade through `interface` passed the guard: take a slot, or refuse it with
    /// 503 `too_many_clients` before the upgrade (every slot taken, or [`MAX_AP_CLIENTS`] through
    /// the access point). Hold the [`Client`] for the life of the connection.
    pub fn admit(&self, interface: Interface) -> Result<Client<'_>, ApiError> {
        self.take(interface, Occupant::Client(Session::new()))
    }

    /// A firmware upload through `interface` takes a slot under the same totals as
    /// [`Hub::admit`]: 503 `too_many_clients` when every slot is taken or [`MAX_AP_CLIENTS`]
    /// are through the access point. The returned [`Client`] never polls anything; hold it for
    /// the life of the upload.
    pub fn admit_upload(&self, interface: Interface) -> Result<Client<'_>, ApiError> {
        self.take(interface, Occupant::Upload)
    }

    fn take(&self, interface: Interface, occupant: Occupant) -> Result<Client<'_>, ApiError> {
        // No borrow outlives a method, so none can nest: `borrow_mut` cannot fail.
        let mut slots = self.slots.borrow_mut();
        let through_ap = slots
            .iter()
            .flatten()
            .filter(|(i, _)| *i == Interface::AccessPoint)
            .count();
        if interface == Interface::AccessPoint && through_ap >= MAX_AP_CLIENTS {
            return Err(ApiError::TooManyClients);
        }
        let slot = slots
            .iter()
            .position(Option::is_none)
            .ok_or(ApiError::TooManyClients)?;
        slots[slot] = Some((interface, occupant));
        Ok(Client { hub: self, slot })
    }

    /// Fans a charger event out to every client; one client's overflow affects only its queue.
    pub fn push_event(&self, event: Event) {
        for (_, o) in self.slots.borrow_mut().iter_mut().flatten() {
            if let Occupant::Client(s) = o {
                s.push_event(event);
            }
        }
    }

    pub fn clients(&self) -> usize {
        self.slots.borrow().iter().flatten().count()
    }
}

impl Default for Hub {
    fn default() -> Self {
        Hub::new()
    }
}

impl Client<'_> {
    pub fn slot(&self) -> usize {
        self.slot
    }

    /// [`Session::poll`] of this client. `info` runs while the hub slot is borrowed: it must not
    /// touch the hub.
    pub fn poll<'i>(
        &self,
        now_ms: u64,
        snapshot: &Snapshot,
        ctx: &StateContext,
        info: impl FnOnce() -> InfoDoc<'i>,
        buf: &mut [u8],
    ) -> Result<Option<usize>, BufferFull> {
        match self.hub.slots.borrow_mut()[self.slot].as_mut() {
            Some((_, Occupant::Client(s))) => s.poll(now_ms, snapshot, ctx, info, buf),
            _ => Ok(None),
        }
    }
}

impl Drop for Client<'_> {
    fn drop(&mut self) {
        self.hub.slots.borrow_mut()[self.slot] = None;
    }
}

/// `WsState` of the contract.
#[derive(Serialize)]
struct StateFrame {
    #[serde(rename = "type")]
    kind: &'static str,
    seq: u32,
    resync: bool,
    state: StateDoc,
}

/// `WsInfo` of the contract.
#[derive(Serialize)]
struct InfoFrame<'a, 'b> {
    #[serde(rename = "type")]
    kind: &'static str,
    info: &'b InfoDoc<'a>,
}

/// `WsEvent` of the contract.
#[derive(Serialize)]
struct EventFrame {
    #[serde(rename = "type")]
    kind: &'static str,
    seq: u32,
    age_ms: u64,
    event: EventDoc,
}

/// `Event` of the contract, discriminated by `kind`.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum EventDoc {
    Status {
        status: StatusDoc,
    },
    Limit {
        permitted_ma: u32,
        binding: &'static str,
    },
    Gates {
        closed_gates: Vec<&'static str, GATE_COUNT>,
    },
    Settings {
        mode: &'static str,
        permanent_ma: u32,
        temporary: Option<TemporaryDoc>,
    },
    Link {
        link: &'static str,
    },
    ControllerRebooted {
        lost_notice: bool,
    },
    HeartbeatMissed {
        while_away: bool,
    },
    ControllerFault {
        fault: &'static str,
        code: u8,
    },
    Button {
        long_press: bool,
        action: &'static str,
        gates: Vec<&'static str, GATE_COUNT>,
    },
    Warning {
        warning: &'static str,
        check: Option<&'static str>,
    },
}

fn gate_names(gates: Gates) -> Vec<&'static str, GATE_COUNT> {
    let mut names = Vec::new();
    for gate in gates.iter() {
        // Cannot fail: the vector holds every gate.
        let _ = names.push(gate_name(gate));
    }
    names
}

const fn check_name(c: SafetyCheck) -> &'static str {
    match c {
        SafetyCheck::Diode => "diode",
        SafetyCheck::Vent => "vent",
        SafetyCheck::Ground => "ground",
        SafetyCheck::StuckRelay => "stuck_relay",
        SafetyCheck::GfiSelfTest => "gfi_self_test",
        SafetyCheck::Temperature => "temperature",
        SafetyCheck::OverCurrent => "over_current",
        SafetyCheck::BootLock => "boot_lock",
    }
}

fn event_doc(kind: EventKind) -> EventDoc {
    match kind {
        EventKind::Status(s) => EventDoc::Status { status: status(s) },
        EventKind::Limit {
            permitted_ma,
            binding,
        } => EventDoc::Limit {
            permitted_ma,
            binding: cap_name(binding),
        },
        EventKind::Gates(g) => EventDoc::Gates {
            closed_gates: gate_names(g),
        },
        EventKind::Settings(s) => EventDoc::Settings {
            mode: mode_name(s.mode),
            permanent_ma: s.permanent_ma,
            temporary: s.temporary.map(|t| TemporaryDoc {
                limit_ma: t.limit_ma,
                until_unix_s: t.until_unix_s,
            }),
        },
        EventKind::Link(l) => EventDoc::Link { link: link_name(l) },
        EventKind::ControllerRebooted { lost_notice } => {
            EventDoc::ControllerRebooted { lost_notice }
        }
        EventKind::HeartbeatMissed { while_away } => EventDoc::HeartbeatMissed { while_away },
        EventKind::ControllerFault(ControllerFault::PostFailed { postcode }) => {
            EventDoc::ControllerFault {
                fault: "post_failed",
                code: postcode,
            }
        }
        EventKind::ControllerFault(ControllerFault::State { state }) => EventDoc::ControllerFault {
            fault: "state",
            code: state,
        },
        EventKind::Button { long_press, action } => {
            let (action, gates) = match action {
                ButtonAction::Paused => ("paused", Vec::new()),
                ButtonAction::Resumed => ("resumed", Vec::new()),
                ButtonAction::ResumeRefused(g) => ("resume_refused", gate_names(g)),
                ButtonAction::ResumeRefusedTooSoon => ("resume_refused_too_soon", Vec::new()),
                ButtonAction::ResumeHeld => ("resume_held", Vec::new()),
                ButtonAction::ResumeCancelled => ("resume_cancelled", Vec::new()),
                ButtonAction::IgnoredModeOff => ("ignored_mode_off", Vec::new()),
                ButtonAction::Reported => ("reported", Vec::new()),
            };
            EventDoc::Button {
                long_press,
                action,
                gates,
            }
        }
        EventKind::Warning(w) => {
            let (warning, check) = match w {
                Warning::SafetyCheckDisabled(c) => ("safety_check_disabled", Some(check_name(c))),
                Warning::UntestedController => ("untested_controller", None),
                Warning::TargetStale => ("target_stale", None),
                Warning::BootLockRefused => ("boot_lock_refused", None),
                Warning::SettingsClamped => ("settings_clamped", None),
                Warning::ButtonNotOwned => ("button_not_owned", None),
            };
            EventDoc::Warning { warning, check }
        }
    }
}

/// The `WsEvent` frame of `event` at `now_ms` (`age_ms` runs from emission to now).
pub fn render_event(event: &Event, now_ms: u64, buf: &mut [u8]) -> Result<usize, BufferFull> {
    let frame = EventFrame {
        kind: "event",
        seq: event.seq,
        age_ms: now_ms.saturating_sub(event.at_ms),
        event: event_doc(event.kind),
    };
    serde_json_core::to_slice(&frame, buf).map_err(|_| BufferFull)
}
