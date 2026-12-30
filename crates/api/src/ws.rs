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
    BoostView, ButtonAction, ChargerState, ControllerFault, EnergyCounters, Event, EventKind,
    LimitValue, ScheduleStatus, SessionLimitView, Value, VehicleStatus, Warning,
};
use evse_core::constraints::Gates;
use evse_core::grid::VoltageSource;
use evse_core::solar::{self, SolarStatus};

use heapless::{Deque, Vec};
use rapi::link::SafetyCheck;
use serde::Serialize;

use crate::console::{render_message, ConsoleSource, Cursor, CONSOLE_MIN_INTERVAL_MS};
use crate::error::ApiError;
use crate::json;
use crate::render::{gate_name, BufferFull, GATE_COUNT, STATE_BUF};
use crate::revision::Digest;
use crate::state::{
    cap_name, link_name, mode_name, state_doc, status, whole_amps, EnergyView, FirmwareProgress,
    InfoDoc, Snapshot, StateContext, StateDoc, StatusDoc, TemporaryDoc, VehicleView,
    SNAPSHOT_MAX_AGE_MS,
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

/// What a console subscription frame asks (`m1-web-ui` D16, `m1-debug-console` D2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subscription {
    /// `{"console":null}`: stop.
    Stop,
    /// `{"console":{}}`: from the oldest line held.
    Oldest,
    /// `{"console":{"after":<u32>,"boot":"<8 hex>"}}`.
    After { after: u32, boot: u32 },
}

/// A cursor over the bytes of one client frame.
struct Scan<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Scan<'_> {
    fn ws(&mut self) {
        while self
            .bytes
            .get(self.at)
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.at += 1;
        }
    }

    /// Skips white space, then takes `lit` if it comes next.
    fn eat(&mut self, lit: &[u8]) -> bool {
        self.ws();
        let found = self.bytes[self.at..].starts_with(lit);
        if found {
            self.at += lit.len();
        }
        found
    }

    /// A JSON integer without sign, fraction, exponent or leading zero, at most `u32::MAX`.
    fn u32(&mut self) -> Option<u32> {
        self.ws();
        let rest = &self.bytes[self.at..];
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 || digits > 10 || (digits > 1 && rest[0] == b'0') {
            return None;
        }
        let value = rest[..digits]
            .iter()
            .fold(0u64, |v, d| v * 10 + u64::from(d - b'0'));
        self.at += digits;
        u32::try_from(value).ok()
    }

    /// A string of exactly eight lower-case hex digits (as the server sends it), as a number.
    fn boot(&mut self) -> Option<u32> {
        if !self.eat(b"\"") {
            return None;
        }
        let digits = self.bytes.get(self.at..self.at + 8)?;
        let mut value = 0u32;
        for d in digits {
            let digit = match d {
                b'0'..=b'9' => d - b'0',
                b'a'..=b'f' => d - b'a' + 10,
                _ => return None,
            };
            value = value << 4 | u32::from(digit);
        }
        self.at += 8;
        self.bytes[self.at..].starts_with(b"\"").then(|| {
            self.at += 1;
            value
        })
    }

    fn end(&mut self) -> bool {
        self.ws();
        self.at == self.bytes.len()
    }
}

/// The members of `{"after":…,"boot":…}`, in either order, each exactly once.
fn cursor_members(scan: &mut Scan<'_>) -> Option<(u32, u32)> {
    let (mut after, mut boot) = (None, None);
    for i in 0..2 {
        if i == 1 && !scan.eat(b",") {
            return None;
        }
        if scan.eat(b"\"after\"") && after.is_none() {
            if !scan.eat(b":") {
                return None;
            }
            after = Some(scan.u32()?);
        } else if scan.eat(b"\"boot\"") && boot.is_none() {
            if !scan.eat(b":") {
                return None;
            }
            boot = Some(scan.boot()?);
        } else {
            return None;
        }
    }
    after.zip(boot)
}

/// The console subscription a client frame holds, if it holds exactly one of the three forms
/// (white space between tokens allowed, the two cursor members in either order). Total: any
/// bytes give `Some` or `None`, never a panic. Everything else, including an `after` that is not
/// a `u32` and a `boot` that is not eight hex digits, is `None`: the frame is ignored.
pub fn parse_subscription(frame: &[u8]) -> Option<Subscription> {
    let mut scan = Scan {
        bytes: frame,
        at: 0,
    };
    if !(scan.eat(b"{") && scan.eat(b"\"console\"") && scan.eat(b":")) {
        return None;
    }
    let sub = if scan.eat(b"null") {
        Subscription::Stop
    } else if scan.eat(b"{") {
        if scan.eat(b"}") {
            // `{}` ends the inner object: the outer `}` follows below.
            Subscription::Oldest
        } else {
            let (after, boot) = cursor_members(&mut scan)?;
            if !scan.eat(b"}") {
                return None;
            }
            Subscription::After { after, boot }
        }
    } else {
        return None;
    };
    (scan.eat(b"}") && scan.end()).then_some(sub)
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
    /// The sum of the installer resource revisions: each only ever increases, so it moves with
    /// any of them, and it is one `u32` in a full hub slot.
    revs: u32,
    /// [`shown_views`] of the per-input view, the solar view, the session limit, the schedule, the
    /// Boost and the values of the car: 4 B in each hub slot, not the views (F41).
    views: u32,
    energy: EnergyView,
    session_charge_min: u32,
}

fn untimed<T>(v: Option<Value<T>>) -> Option<Value<T>> {
    v.map(|v| Value {
        observed_at_ms: 0,
        ..v
    })
}

/// What a client sees of the views, ages apart: status, value and `retained` of each shedding
/// input, never the receive time, which moves on every message of the meter; and the solar view,
/// whose hold ends at a fixed time; the session limit, what it counted at the granularity of the
/// meter's values (whole Wh, whole minutes); the schedule and the Boost, but neither the present
/// minute nor the time left, which the forced refresh carries; and the values of the car, with the
/// expected end of its charge, not the time left, and only whether each age is known; and the access
/// by badge. A digest: a
/// collision would hold one change back until the forced refresh.
fn shown_views(ctx: &StateContext, now_ms: u64) -> u32 {
    let (view, solar, limit) = (&ctx.shedding, &ctx.solar, ctx.session_limit);
    let mut d = Digest::new();
    for input in &view.0 {
        d.write_bool(input.is_some());
        if let Some(i) = input {
            d.write(&[i.status as u8]);
            d.write_bool(i.retained);
            d.write_bool(i.reading.is_some());
            d.write_u32(i.reading.map_or(0, |(value, _)| value as u32));
        }
    }
    // Destructured without `..`: a new member fails to compile here until it is digested.
    let SolarStatus {
        enabled,
        state,
        hold_until_ms,
        grid_power_w,
        battery_power_w,
        solar_power_w,
    } = solar.0;
    d.write_bool(enabled);
    d.write(&[match state {
        solar::State::Off => 0,
        solar::State::Waiting => 1,
        solar::State::Following => 2,
        solar::State::Holding => 3,
        solar::State::NoData(solar::Reason::OptionOff) => 4,
        solar::State::NoData(solar::Reason::Input(r)) => 5 + r as u8,
    }]);
    d.write_bool(hold_until_ms.is_some());
    d.write(&hold_until_ms.unwrap_or(0).to_be_bytes());
    for w in [grid_power_w, battery_power_w, solar_power_w] {
        d.write_bool(w.is_some());
        d.write_u32(w.unwrap_or(0) as u32);
    }
    d.write_bool(limit.is_some());
    if let Some(SessionLimitView { limit, used }) = limit {
        let (kind, target, used) = match limit.value {
            LimitValue::DurationS(target) => (0, target, used / 60),
            LimitValue::EnergyWh(target) => (1, target, used),
            LimitValue::SocPct(target) => (2, target, 0),
            LimitValue::RangeKm(target) => (3, target, 0),
            LimitValue::RangeMi(target) => (4, target, 0),
        };
        d.write(&[kind]);
        d.write_u32(target);
        d.write_u32(used);
        d.write_bool(limit.reached);
    }
    // Destructured without `..`, as above.
    let ScheduleStatus {
        in_slot,
        goal_reached,
        now_minute: _,
        next_minute,
    } = ctx.schedule.status;
    d.write_bool(ctx.schedule_enabled);
    d.write(&[match in_slot {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    }]);
    d.write_bool(goal_reached);
    d.write_bool(next_minute.is_some());
    d.write_u32(next_minute.unwrap_or(0));
    d.write_bool(ctx.schedule.boost.is_some());
    if let Some(BoostView { until_ms }) = ctx.schedule.boost {
        d.write_bool(until_ms.is_some());
        d.write(&until_ms.unwrap_or(0).to_be_bytes());
    }
    digest_vehicle(&ctx.vehicle, &mut d);
    // The name, not the view: the unknown badge ends by the time alone.
    d.write(ctx.rfid.name(now_ms).as_bytes());
    d.write_bool(ctx.rfid.remote_start);
    let h = d.finish();
    (h ^ (h >> 32)) as u32
}

/// The part of [`shown_views`] for the values of the car.
fn digest_vehicle(view: &VehicleView, d: &mut Digest) {
    d.write_u32(view.sources.into());
    // Destructured without `..`, as above.
    let VehicleStatus {
        range_unit,
        soc_pct,
        range,
        charge_ends_at_ms,
        charge_limit_pct,
    } = view.status;
    d.write(&[range_unit as u8]);
    for value in [soc_pct, range, charge_limit_pct] {
        d.write_bool(value.is_some());
        d.write_u32(value.map_or(0, |v| v.value));
        d.write_bool(value.is_some_and(|v| v.received_at_ms.is_some()));
    }
    d.write_bool(charge_ends_at_ms.is_some());
    d.write(&charge_ends_at_ms.unwrap_or(0).to_be_bytes());
}

fn shown(snapshot: &Snapshot, now_ms: u64, ctx: &StateContext) -> Shown {
    let mut state = snapshot.state;
    // The observation times move on every reading; only values and staleness are shown.
    state.controller_capacity_ma = untimed(state.controller_capacity_ma);
    state.measured_current_ma = untimed(state.measured_current_ma);
    if let VoltageSource::Measured { received_at_ms } = &mut state.voltage.source {
        *received_at_ms = 0;
    }
    state.power_w = untimed(state.power_w);
    // Core 1's counters change on every reading; the meter on core 0 shows the energy, at the
    // granularity a client sees: whole Wh, and the session time in whole minutes (the forced
    // refresh every `STATE_MAX_INTERVAL_MS` carries the seconds).
    state.energy = EnergyCounters::default();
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
        revs: ctx
            .limits_rev
            .wrapping_add(ctx.system_rev)
            .wrapping_add(ctx.shedding_rev)
            .wrapping_add(ctx.solar_rev)
            .wrapping_add(ctx.schedule_rev),
        views: shown_views(ctx, now_ms),
        energy: EnergyView {
            session_charge_time_s: 0,
            ..ctx.energy
        },
        session_charge_min: ctx.energy.session_charge_time_s / 60,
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
    /// Where the console subscription reads next; `None` when the client is not subscribed.
    console: Option<Cursor>,
    /// The earliest time of the next console message (at most one per
    /// [`CONSOLE_MIN_INTERVAL_MS`]). Not an `Option`: the hub slot is full.
    console_due_ms: u64,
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
            console: None,
            console_due_ms: 0,
        }
    }

    /// A client frame of `payload` bytes arrived; `is_text` is true only for a complete (FIN)
    /// text frame, so a binary, continuation or fragmented frame is never read as a
    /// subscription. A payload over [`MAX_CLIENT_FRAME`] closes the connection (1009); a
    /// subscription (see [`parse_subscription`]) sets or clears this session's console cursor,
    /// replacing the previous one; any other frame is ignored and changes nothing. A
    /// subscription is not a command and writes no log line.
    pub fn on_client_frame(&mut self, is_text: bool, payload: &[u8]) -> ClientAction {
        if client_frame(payload.len()) == ClientAction::Close {
            return ClientAction::Close;
        }
        if is_text {
            match parse_subscription(payload) {
                Some(Subscription::Stop) => self.console = None,
                Some(Subscription::Oldest) => self.console = Some(Cursor::Oldest),
                Some(Subscription::After { after, boot }) => {
                    self.console = Some(Cursor::After { after, boot });
                }
                None => {}
            }
        }
        ClientAction::Ignore
    }

    /// The console cursor, for tests and the glue's diagnostics.
    pub fn console_cursor(&self) -> Option<Cursor> {
        self.console
    }

    /// [`Self::poll`], then the console step (`m1-web-ui` D16 order, step 6): a console message
    /// when the session is subscribed, [`CONSOLE_MIN_INTERVAL_MS`] have passed since the last
    /// one and the ring holds lines past the cursor. Every state, `info` and event due goes
    /// first, so a state that falls due while a console message is written waits for that one
    /// message only. Needs a buffer of [`FRAME_BUF`] bytes or more for the console message.
    pub fn poll_with_console<'i, S: ConsoleSource>(
        &mut self,
        now_ms: u64,
        snapshot: &Snapshot,
        ctx: &StateContext,
        info: impl FnOnce() -> InfoDoc<'i>,
        console: &S,
        buf: &mut [u8],
    ) -> Result<Option<usize>, BufferFull> {
        if let Some(len) = self.poll(now_ms, snapshot, ctx, info, buf)? {
            return Ok(Some(len));
        }
        let Some(cursor) = self.console else {
            return Ok(None);
        };
        if now_ms < self.console_due_ms {
            return Ok(None);
        }
        let Some(message) = render_message(console, cursor, buf)? else {
            return Ok(None);
        };
        self.console = Some(Cursor::Next(message.next));
        self.console_due_ms = now_ms.saturating_add(CONSOLE_MIN_INTERVAL_MS);
        Ok(Some(message.len))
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
        json::to_slice(&InfoFrame { kind: "info", info }, buf)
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
        // A state that overflowed `buf` would silence the stream with no trace: nothing is marked
        // as sent, so every later poll fails here again, and this crate has no logger. Only the
        // worst-case tests of the buffer sizes guard against it.
        let len = json::to_slice(&frame, buf)?;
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
/// them at once, at boot (`m1-web-ui` F41, D19). A test asserts its upper bound, 1,024 B, and
/// **the slot is nearly full** (1,016 B on the host since `m2-solar-divert`): anything more in
/// [`Session`] has to take the room of something else.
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

impl Client<'_> {
    /// [`Session::on_client_frame`] of this client.
    pub fn on_client_frame(&self, is_text: bool, payload: &[u8]) -> ClientAction {
        match self.hub.slots.borrow_mut()[self.slot].as_mut() {
            Some((_, Occupant::Client(s))) => s.on_client_frame(is_text, payload),
            _ => client_frame(payload.len()),
        }
    }

    /// [`Session::poll_with_console`] of this client. `info` runs while the hub slot is
    /// borrowed: it must not touch the hub.
    pub fn poll_with_console<'i, S: ConsoleSource>(
        &self,
        now_ms: u64,
        snapshot: &Snapshot,
        ctx: &StateContext,
        info: impl FnOnce() -> InfoDoc<'i>,
        console: &S,
        buf: &mut [u8],
    ) -> Result<Option<usize>, BufferFull> {
        match self.hub.slots.borrow_mut()[self.slot].as_mut() {
            Some((_, Occupant::Client(s))) => {
                s.poll_with_console(now_ms, snapshot, ctx, info, console, buf)
            }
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

pub(crate) fn check_name(c: SafetyCheck) -> &'static str {
    names!(c, SafetyCheck {
        Diode => "diode",
        Vent => "vent",
        Ground => "ground",
        StuckRelay => "stuck_relay",
        GfiSelfTest => "gfi_self_test",
        Temperature => "temperature",
        OverCurrent => "over_current",
        BootLock => "boot_lock",
    })
}

fn event_doc(kind: EventKind) -> EventDoc {
    match kind {
        EventKind::Status(s) => EventDoc::Status { status: status(s) },
        EventKind::Limit {
            permitted_ma,
            binding,
        } => EventDoc::Limit {
            permitted_ma: whole_amps(permitted_ma),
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
    json::to_slice(&frame, buf)
}
