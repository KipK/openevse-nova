//! The MQTT task on core 0 (change `m2-mqtt-client`, design D3 to D8, tasks 5.1 to 5.5): one
//! station TCP socket, `minimq` on top of it, the readings of the measurements and of the car in
//! `shared::MQTT_READINGS`, the state published under `<base>/`.
//!
//! Every decision L1 can test lives in `api::mqtt` (the backoff, the dispatch with its retain
//! rules (D11) and rev-tagged writes, the admission of the commands, the publication scheduler, the
//! installer resource). This file owns the socket, the buffers, the client library and the clock.
//! **Nothing here sends RAPI, touches a setting or writes flash.** A message on a measurement topic
//! can only update a reading (spec "MQTT never acts on the charger"). A message under `<base>/set/`
//! can only become an `Admitted` command (`api::mqtt::command`, `m3-mqtt-discovery` D4), which takes
//! the path of the HTTP commands, `command_path::submit`. `tests/mqtt_never_acts.rs` of `api` checks
//! both structurally.
//!
//! **Memory (D5).** A session takes its memory from the heap when an attempt starts and frees it
//! when the session ends: the two TCP buffers (1024 B each) or the `tls::Memory` of an encrypted one,
//! one `minimq` buffer (512 B for one inbound packet, 1024 B transmit arena) and the boxed session
//! future. Outside a session (disabled, waiting for the network, backoff, yielded, stopped) the task
//! holds no heap. Admission is one synchronous step with no `.await`, [`admit`]: the stop, restart and
//! yield flags, the upload memory count, the settings rev, then every allocation, each one fallible and
//! floor-checked (`http::try_buffer`, `http::try_box_with`), so a refusal frees what was taken and is
//! `no_memory`, never a reset. An encrypted session leaves the reserve of an update free as well, what
//! its handshake takes included (`m6-mqtt-tls` D7). [`HELD_BYTES`] publishes what the session holds, for
//! the admission of an update or a language, which count on it.
//!
//! **Ownership of the socket (F8).** The task owns the socket and the buffers outside the session
//! future. However the session ends (error, settings change, upload yield, link down, factory
//! reset) the future is dropped first, then the socket is aborted (`abort()`), flushed for at most
//! 200 ms so the RST goes out (A28), dropped, and only then are the buffers wiped and freed.
//!
//! **Restart (`m6-mqtt-tls` D6).** Once a restart is requested no attempt starts: the loop stops for
//! good, and an attempt that is not connected yet is cut at once ([`watch`], woken by
//! [`restart_requested`]). A session that is open goes on until the reset, as do its commands.
//!
//! **Encryption (`m6-mqtt-tls` D3 to D6).** With the option `tls` the session runs on a verified TLS
//! connection or not at all: [`encrypted`] asks for the stored certificate (`broker_certificate`), opens
//! the TCP connection, verifies the broker, and only then is the CONNECT written. Nothing falls back to
//! a clear one. No such attempt before the image is confirmed. The session itself is the same for both,
//! over a [`Link`]. What is dropped of `poll()` loses nothing with TLS either (`tls_client`).
//!
//! **Cancellation (A19).** `poll()` and `subscribe()` are cancel-safe (the read of embassy-net's
//! `TcpSocket` copies bytes only in the poll that returns `Ready`); `publish()` is not, so it never
//! sits in a `select`: it runs under a 5000 ms bound, and a timeout or an error ends the session,
//! whose client is then discarded. A settings change or a factory reset is the only end that sends
//! a DISCONNECT: the session sees it at a step boundary (one message read or published away),
//! publishes `offline` (retained, old base topic, within 700 ms) and closes in order, so the
//! broker sends no will; the [`watch`] future cuts it at 1000 ms, and the abort then lets the will
//! go out. An attempt not connected yet (DNS, TCP connect, CONNECT, SUBSCRIBE) is cut at
//! once instead: nothing of it goes out after the change (safety review N1). The yield, the link
//! going down and a lost session drop the future at whatever `.await` it is in.
//!
//! **Order and pace (`m3-mqtt-discovery` D5).** The measurement topics are subscribed first; then
//! comes the first round of values, `status` first, then `online`: nothing shows a state from before
//! a cut as current. Then come the optional subscriptions ([`Optional`]), one at a time, which the
//! broker may refuse without ending the session: the overrun signal (`m5-overrun-signal` D1), the
//! commands, Home Assistant, then the topics of the car (`m3-vehicle-data` D1). Once those before
//! the car's are answered come the announcements of the entities (`api::mqtt::announce`), in turn
//! with the values. Each publish waits for the broker's acknowledgement (A23) and nothing is read
//! meanwhile, so the loop reads every message received, then sends one.
//!
//! **Commands (`m3-mqtt-discovery` D4).** [`receive`] handles every message of a session and waits
//! for the outcome of a command: no queue, and the order of arrival is kept. A session that ends
//! during the wait drops it, and with it the command unless core 1 ran it (`command_path`).
//!
//! **Core-0 share (D6).** Every return of `poll()` counts toward 8 per turn, then `yield_now`; no
//! log line per message.
//!
//! **Settings (I3).** The applier is [`completed`], called by the `config` task for every
//! completion, in every state of this task: on `MqttStored` it bumps the rev and clears every
//! reading in one critical section (`ReadingCells::mqtt_stored`), then wakes the task. On
//! `VehicleStored` the same, for the values of the car only (`ReadingCells::vehicle_stored`). A
//! factory reset stops the session when it begins ([`factory_reset_began`]):
//! `ConfigManager::mqtt()` keeps the erased settings until the restart, so the task makes no
//! attempt until then (D7).
//!
//! **Upload yield (task 5.6, D5).** The upload that holds the update latch, once its PIN matched or
//! at once when the Firmware page is open, takes the resume token ([`request_yield`]) and waits for
//! [`held_bytes`] to be 0; the task drops its session at any `.await` (abort, no DISCONNECT, so the
//! broker publishes the will) and stays `yielded` while the token lives or any upload memory
//! ([`upload_memory`]: work blocks and boxed updates of `ota.rs`) exists. It attempts only with
//! both gone, checked in the same synchronous step as its allocations, and looks again every 20 ms
//! without the backoff (I9, I10). The readings are not cleared by the yield.

use core::cell::Cell;
use core::fmt::Write as _;
use core::pin::Pin;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use alloc::boxed::Box;
use alloc::vec::Vec;
use api::error::ApiError;
use api::mqtt::announce::{Announced, Pass, Step};
use api::mqtt::command::{Admission, Commands, FILTER_SUFFIX, Message, REFUSED_SUFFIX, Refusal};
use api::mqtt::discovery::Device;
use api::mqtt::dispatch::{Dispatched, SessionRx, dispatch};
use api::mqtt::publish::{FREED_INTERVAL_MS, Observation, Scheduler, SliceWriter, Topic, observe};
use api::mqtt::reconnect::{
    ErrorKind, Reconnect, STABLE_SESSION_MS, connack_error, cut_closing_session,
    held_for_image_mark,
};
use api::mqtt::resource::{ConnectionState, SessionStatus, ends_the_session, mqtt_result};
use api::mqtt::upload_yield::{Resume, UploadMemory, YieldGate};
use config::{CERTIFICATE_MAX, Completion, MqttProtocol, MqttSettings};
use embassy_futures::select::{Either, Either3, select, select3};
use embassy_futures::yield_now;
use embassy_net::dns::DnsQueryType;
use embassy_net::tcp::{self, TcpSocket};
use embassy_net::{IpAddress, IpEndpoint, Stack};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use embedded_io_async::{Error as _, ErrorType, Read, Write};
use evse_core::measurement::Quantity;
use heapless::String;
use log::{info, warn};
use minimq::{
    ConfigBuilder, Error as MqError, InboundPublish, Op, PeerError, Protocol, PubError,
    Publication, Session, SubscriptionOptions, ToPayload, TopicFilter, Will,
};

use tls_client::{CertificateDer, LETS_ENCRYPT, TlsError, Trust, authority};

use crate::broker_certificate::{self, Stored};
use crate::command_path;
use crate::config_task::read_config;
use crate::handover_note::{attempt_word, mark_attempt};
use crate::http::{split_version, state_context, try_box_with, try_buffer};
use crate::net;
use crate::ota::HEAP_RESERVE_HELD_BYTES;
use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::rng::{self, Purpose};
use crate::shared::{MQTT_READINGS, published_session_limit, published_state};
use crate::sntp::unix_s;
use crate::storage::base_mac;
use crate::tls::{self, Records, Stream, Tcp, wipe};
use crate::wifi::station_rssi_dbm;

/// TCP buffers of one clear session (D5, A29).
const TCP_RX: usize = 1024;
const TCP_TX: usize = 1024;
/// The one `minimq` buffer: `rx` holds exactly one inbound packet (and is announced as the Maximum
/// Packet Size under MQTT 5, so the broker withholds larger ones, D5), `tx` is the transmit arena
/// (the largest QoS 0 packet is the CONNECT, about 230 B, A19).
const MQTT_RX: usize = 512;
const MQTT_TX: usize = 1024;

const KEEPALIVE_S: u16 = 30;
/// smoltcp aborts a socket that hears nothing from its peer for this long. A quiet broker sends
/// nothing between PINGRESPs, and minimq sends PINGREQ only 25 s after the last outbound packet, so
/// this must exceed that: 1.5 × the keepalive, the bound the broker applies to Nova. A lost broker
/// is found earlier by minimq's ping timeout (D3). It was 20 s, which cut every quiet session
/// after 20 s (found at L3 on 2026-12-20; L2 never had 20 s of silence).
const SOCKET_TIMEOUT: Duration = Duration::from_secs(KEEPALIVE_S as u64 * 3 / 2);
/// DNS, TCP connect and CONNECT (D3).
const STEP_TIMEOUT: Duration = Duration::from_secs(10);
/// A `publish()` or SUBSCRIBE write that does not complete is a lost session: minimq's keepalive
/// timer runs only inside `poll()` (D3).
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// The `offline` publish of an orderly close, which leaves the rest of the grace to the DISCONNECT.
const OFFLINE_TIMEOUT: Duration = Duration::from_millis(700);
/// Look-up period of [`watch`] once a settings change is pending, so the grace is kept to ~20 ms.
const SETTINGS_TICK: Duration = Duration::from_millis(20);
/// How often the scheduler is asked what is due, once it answered nothing.
const LOOK_TICK: Duration = Duration::from_secs(1);
/// The same until the settings changed by a command are due: each has its own time, and a later
/// command moves the end of the wait.
const ANSWER_TICK: Duration = Duration::from_millis(200);
const FREED_INTERVAL: Duration = Duration::from_millis(FREED_INTERVAL_MS);
/// Least time between the end of a publish and the next one (`m3-mqtt-discovery` D5).
const PUBLISH_GAP: Duration = Duration::from_millis(50);
/// Reading without a pause holds a due publish back no longer than this (D5).
const READ_MAX: Duration = Duration::from_secs(1);
/// `online` goes out this long after the subscriptions at the latest, the values published or not.
const ONLINE_WAIT: Duration = Duration::from_secs(10);
/// Resume check while yielded: the upload's memory may be freed by another task at any time (D5).
const YIELD_TICK: Duration = Duration::from_millis(20);
/// The longest wait without a look at the clock (`m6-mqtt-tls` D6) or the image mark.
const IDLE_MAX: Duration = Duration::from_secs(1);
/// `poll()` returns handled per turn before `yield_now` (D6, F5).
const TURN: u8 = 8;
/// Where Home Assistant says that it starts (`m3-mqtt-discovery` A13).
const HOME_ASSISTANT_STATUS: &str = "homeassistant/status";

/// The yield flag (held by the upload's resume token) and the live upload memory count (D5, F1,
/// I9): `api::mqtt::upload_yield`.
static UPLOAD_YIELD: YieldGate = YieldGate::new();
/// The heap the session holds, 0 outside a session: the sum of every [`Held`]. An update and a language
/// count it as free in their admission, and wait for it to be 0 (D5 step 3).
static HELD_BYTES: AtomicUsize = AtomicUsize::new(0);

/// A factory reset began: no session and no attempt until the restart (D7).
static STOPPED: AtomicBool = AtomicBool::new(false);

/// Wakes the task's own loop and the [`watch`] of a running session.
static TASK_WAKE: Signal<CS, ()> = Signal::new();
/// Wakes the running session on a settings change, so it closes in order (D3).
static SESSION_WAKE: Signal<CS, ()> = Signal::new();
/// The verdict of the staged PUT of `installer/mqtt`, `installer/measurements` or
/// `installer/vehicle` (`api::mqtt::resource::mqtt_result`), latest wins; the handler resets it
/// before it stages (as `config_task::SYSTEM_RESULT`).
pub static RESULT: Signal<CS, Result<(), ApiError>> = Signal::new();
/// What `GET installer/mqtt`, `installer/measurements` and `installer/vehicle` show of the task.
/// Core 0 only; every hold is one copy.
static STATUS: Mutex<CS, Cell<SessionStatus>> = Mutex::new(Cell::new(SessionStatus::new()));

/// Test images only, set by `POST /debug/mqtt` for `tests/l2/test_mqtt_state.py`: a wait after each
/// publish, as behind a broker that acknowledges late (A23).
#[cfg(feature = "test-hooks")]
pub static ACK_DELAY_MS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
/// The same route: log each publish's time and each message as it is decoded.
#[cfg(feature = "test-hooks")]
pub static TRACE: AtomicBool = AtomicBool::new(false);

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// The status block of `GET installer/mqtt`; its state is `mqtt_state` of the measurements.
pub fn status() -> SessionStatus {
    STATUS.lock(Cell::get)
}

fn update_status(f: impl FnOnce(&mut SessionStatus)) {
    STATUS.lock(|s| {
        let mut v = s.get();
        f(&mut v);
        s.set(v);
    });
}

fn set_state(state: ConnectionState) {
    let mut changed = false;
    update_status(|s| {
        changed = s.state != state;
        s.state = state;
        if state != ConnectionState::Connected {
            s.connected_since_ms = None;
        }
    });
    if changed {
        info!("mqtt: {}", state.as_str());
    }
}

fn set_error(kind: ErrorKind) {
    update_status(|s| s.last_error = Some((kind, now_ms())));
    warn!("mqtt: session ended: {:?}", kind);
}

/// The broker refused `optional`, or gave no answer in time: the session goes on without it. The
/// name of a vehicle topic stays until the session ends, or until a message comes on that topic
/// (`m3-vehicle-data` D1).
fn set_refused(optional: Optional) {
    update_status(|s| {
        s.last_error = Some((ErrorKind::Refused, now_ms()));
        match optional {
            Optional::Commands => s.commands_refused = true,
            Optional::HomeAssistant | Optional::Overrun => {}
            Optional::Vehicle(quantity) => s.vehicle_refused |= 1 << quantity.index(),
        }
    });
    // One text for all: a table of names would be placed in static RAM. The status tells which.
    warn!("mqtt: an optional subscription was refused");
}

/// The settings applier and the PUT verdict, called by the `config` task for every completion
/// (I3, D7). On `MqttStored` the rev bump and the clear of every reading happen in one critical
/// section, whatever state the task is in, and before the PUT is answered. `VehicleStored` is the
/// same for the values of the car alone (`m3-vehicle-data` D1); the refused topics are of the
/// settings before it.
pub fn completed(completion: &Completion) {
    let rev = match completion {
        // A broker certificate stored, removed or half replaced acts as new settings do.
        c if ends_the_session(c) => {
            read_config(|c| MQTT_READINGS.mqtt_stored(c.mqtt(), c.vehicle()))
        }
        Completion::VehicleStored => {
            update_status(|s| s.vehicle_refused = 0);
            read_config(|c| MQTT_READINGS.vehicle_stored(c.vehicle()))
        }
        _ => None,
    };
    if rev.is_some() {
        SESSION_WAKE.signal(());
        TASK_WAKE.signal(());
    }
    if let Some(result) = mqtt_result(completion) {
        RESULT.signal(result);
    }
}

/// A factory reset began (`config` task, at `factory_reset`): stop the session and make no
/// attempt until the restart (D7).
pub fn factory_reset_began() {
    if !STOPPED.swap(true, Ordering::AcqRel) {
        info!("mqtt: factory reset began, no session until the restart");
    }
    SESSION_WAKE.signal(());
    TASK_WAKE.signal(());
}

/// A restart is requested, and its flag is set already: an attempt under way ends now.
pub fn restart_requested() {
    // Nor is the reset the broker's doing: a session already open goes on until it.
    mark_attempt(false);
    TASK_WAKE.signal(());
}

/// The resume token of an upload or a language: the yield lasts while it lives (D5 step 3).
pub type ResumeToken = Resume<'static>;

/// Asks for the session's memory (D5 step 3). Called by the holder of the update latch only, after
/// its proof (PIN or open page) and the hold's proof wait (change `m2-ota-not-while-charging` D9),
/// and by an admitted language, in `LanguageJob::start` (change `m6-language-packs` D4). `None` when
/// a token already lives (not reachable: an update and a language refuse each other). The task drops its
/// session at its next `.await`; the caller then waits for [`held_bytes`] to be 0. No wake on the
/// token's drop: a yielded task looks every [`YIELD_TICK`].
pub fn request_yield() -> Option<ResumeToken> {
    let token = UPLOAD_YIELD.request();
    TASK_WAKE.signal(());
    token
}

/// Counts a work block or a boxed update while the guard lives (F1).
pub fn upload_memory() -> UploadMemory<'static> {
    UPLOAD_YIELD.upload_memory()
}

/// The heap the session holds now, for `fw::admit`'s free heap and the upload's wait.
pub fn held_bytes() -> usize {
    HELD_BYTES.load(Ordering::Acquire)
}

/// Counts a block of the session in [`held_bytes`] while it lives. Made in the step that takes the block,
/// and dropped after it.
pub struct Held(usize);

impl Held {
    pub fn new(bytes: usize) -> Self {
        HELD_BYTES.fetch_add(bytes, Ordering::AcqRel);
        Self(bytes)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        HELD_BYTES.fetch_sub(self.0, Ordering::AcqRel);
    }
}

/// An upload holds the memory, or asked for it: no session, no attempt.
fn yield_active() -> bool {
    UPLOAD_YIELD.active()
}

/// The session must close in order: new settings, or a factory reset (D3, D7).
fn closing(rev: u32) -> bool {
    MQTT_READINGS.rev() != rev || STOPPED.load(Ordering::Acquire)
}

/// Why a running attempt was cut from outside.
#[derive(Clone, Copy, Debug)]
enum Cancel {
    Yield,
    /// A restart is requested, and the session was not connected yet: a connected one is left to
    /// the reset.
    Restart,
    /// A factory reset, and the session did not close in order within the grace
    /// (`SETTINGS_GRACE_MS`), or it was not connected yet (cut at once).
    Reset,
    LinkDown,
    /// New settings, and the session did not close in order within the grace, or it was not
    /// connected yet (cut at once).
    Settings,
}

/// How an attempt ended.
enum Outcome {
    Failed(ErrorKind),
    /// The session closed in order for new settings (or the rev moved before it started).
    Settings,
    Cancelled(Cancel),
}

/// Ends an attempt from outside: a factory reset, an upload, the station losing its address, a
/// restart requested before the session is connected, or
/// the settings changing under a session that did not close within the grace period, or that was
/// not connected yet (then at once: no DISCONNECT to send, and no CONNECT or SUBSCRIBE may go out
/// after the close began; safety review N1). Every wake is followed by a look at them all,
/// so a spurious signal costs one pass. `Connected` is set by the session with no `.await` before
/// its next look at `closing`, so a session seen not connected here has not reached that look.
async fn watch(stack: Stack<'static>, rev: u32) -> Cancel {
    let mut closing_since: Option<Instant> = None;
    loop {
        if yield_active() {
            return Cancel::Yield;
        }
        if net::station_address(stack).is_none() {
            return Cancel::LinkDown;
        }
        let (state, since) = (status().state, status().connected_since_ms);
        if crate::restart::requested() && state != ConnectionState::Connected {
            return Cancel::Restart;
        }
        if since.is_some_and(|since| now_ms().saturating_sub(since) >= STABLE_SESSION_MS) {
            mark_attempt(false);
        }
        let tick = if closing(rev) {
            let since = *closing_since.get_or_insert_with(Instant::now);
            let connected = state == ConnectionState::Connected;
            if cut_closing_session(connected, since.elapsed().as_millis()) {
                return if STOPPED.load(Ordering::Acquire) {
                    Cancel::Reset
                } else {
                    Cancel::Settings
                };
            }
            SETTINGS_TICK
        } else {
            Duration::from_secs(1)
        };
        select(TASK_WAKE.wait(), Timer::after(tick)).await;
    }
}

/// Wait for a wake or `limit` (`None`: for a wake only).
async fn idle(limit: Option<Duration>) {
    match limit {
        Some(limit) => {
            select(TASK_WAKE.wait(), Timer::after(limit)).await;
        }
        None => TASK_WAKE.wait().await,
    }
}

/// A jitter of ±20 % for one backoff (D3). A refused draw (never expected once the radio runs) is
/// 0.
fn jitter_permille() -> i32 {
    let mut b = [0u8; 2];
    if rng::fill(Purpose::MqttJitter, &mut b).is_err() {
        return 0;
    }
    i32::from(u16::from_le_bytes(b) % 401) - 200
}

/// What the task keeps from one session to the next: when each topic was published, the rate
/// counts of the commands, and whether announcements may be on the broker. And the host name in
/// force.
struct Kept {
    host: &'static str,
    scheduler: Scheduler,
    commands: Commands,
    announced: Announced,
}

/// `mqtt` (core 0): see the module doc. `host`: the host name in force. Never ends.
#[embassy_executor::task]
pub async fn mqtt_task(stack: Stack<'static>, host: &'static str) -> ! {
    let mut policy = Reconnect::at_start(attempt_word(), now_ms());
    mark_attempt(false);
    if policy.is_held(now_ms()) {
        warn!("mqtt: reset during an encrypted attempt, no other one for 5 minutes");
    }
    let mut kept = Kept {
        host,
        scheduler: Scheduler::new(),
        commands: Commands::new(),
        announced: Announced::new(),
    };
    let mut seen_rev = MQTT_READINGS.rev();
    loop {
        let now = now_ms();
        let rev = MQTT_READINGS.rev();
        if rev != seen_rev {
            seen_rev = rev;
            policy.settings_changed(now);
        }
        if STOPPED.load(Ordering::Acquire) {
            // The policy refuses every attempt from now on (`Reconnect::stop`, L1).
            policy.stop();
            set_state(ConnectionState::Disabled);
            idle(None).await;
            continue;
        }
        let (enabled, home_assistant, waits_for_mark) = read_config(|c| {
            let s = c.mqtt();
            let waits = held_for_image_mark(s.tls, c.is_image_confirmed());
            (s.enabled, s.home_assistant, waits)
        })
        .unwrap_or_default();
        kept.announced.stored(home_assistant);
        if !enabled {
            set_state(ConnectionState::Disabled);
            idle(None).await;
            continue;
        }
        if yield_active() {
            if !policy.is_yielded() {
                policy.yield_to_upload();
            }
            set_state(ConnectionState::Yielded);
            idle(Some(YIELD_TICK)).await;
            continue;
        }
        // After the yield: an update that succeeded stays `yielded` until its restart. Never undone, so
        // the task has nothing more to wait for than a factory reset or another update.
        if crate::restart::requested() {
            policy.stop();
            set_state(ConnectionState::Backoff);
            idle(None).await;
            continue;
        }
        // The upload's memory is gone and it did not end in a restart: attempt at once, without
        // the backoff (I10). A no-op when the policy was not yielded.
        policy.resume(now);
        if net::station_address(stack).is_none() {
            set_state(ConnectionState::WaitingNetwork);
            idle(Some(IDLE_MAX)).await;
            continue;
        }
        if unix_s().is_some() {
            policy.clock_is_set(now);
        }
        // The mark is never undone, and the option cannot be turned on before it (409).
        if waits_for_mark || !policy.may_attempt(now) {
            set_state(ConnectionState::Backoff);
            let wait = policy
                .next_attempt_at()
                .map(|at| Duration::from_millis(at.saturating_sub(now)))
                .filter(|_| !waits_for_mark);
            idle(Some(wait.unwrap_or(IDLE_MAX).min(IDLE_MAX))).await;
            continue;
        }
        set_state(ConnectionState::Connecting);
        let outcome = attempt(stack, &mut kept).await;
        let ended = now_ms();
        if let Some(since) = status().connected_since_ms {
            policy.connected(since);
        }
        set_state(ConnectionState::Backoff);
        match outcome {
            Outcome::Failed(kind) => {
                set_error(kind);
                policy.failed(ended, kind, jitter_permille());
            }
            Outcome::Cancelled(Cancel::LinkDown) => {
                set_error(ErrorKind::Tcp);
                policy.failed(ended, ErrorKind::Tcp, jitter_permille());
            }
            // The next pass of the loop reads the rev, the flags and the link.
            Outcome::Settings | Outcome::Cancelled(_) => {}
        }
    }
}

/// The buffers of the socket, and of TLS.
enum Buffers {
    Clear { rx: Vec<u8>, tx: Vec<u8> },
    Encrypted(tls::Memory),
}

impl Buffers {
    fn take(encrypted: bool) -> Option<Self> {
        if encrypted {
            return tls::Memory::take().ok().map(Self::Encrypted);
        }
        let (rx, tx) = (try_buffer(TCP_RX)?, try_buffer(TCP_TX)?);
        Some(Self::Clear { rx, tx })
    }

    fn bytes(&self) -> usize {
        match self {
            Self::Clear { .. } => TCP_RX + TCP_TX,
            Self::Encrypted(_) => tls::MEMORY_BYTES,
        }
    }

    fn split(&mut self) -> (Tcp<'_>, Option<Records<'_>>) {
        match self {
            Self::Clear { rx, tx } => (Tcp { rx, tx }, None),
            Self::Encrypted(memory) => {
                let (tcp, records) = memory.split();
                (tcp, Some(records))
            }
        }
    }

    fn wipe(&mut self) {
        match self {
            Self::Clear { tx, .. } => wipe(tx),
            Self::Encrypted(memory) => memory.wipe(),
        }
    }
}

/// What one attempt holds from its admission to its end, but for its future. `_held` is the last, so
/// it is dropped after what it counts.
struct Memory {
    buffers: Buffers,
    storage: Vec<u8>,
    _held: Held,
}

/// What is looked at, in one step with the allocations: stop, restart and yield flags, upload memory,
/// settings rev. No `.await` here and none between this call and the end of the admission in
/// [`attempt`], so an upload on the same core cannot slip in.
fn admit(rev: u32, encrypted: bool) -> Result<Memory, Outcome> {
    if STOPPED.load(Ordering::Acquire) {
        return Err(Outcome::Cancelled(Cancel::Reset));
    }
    // Asked as the name was found, before `watch` looked: the loop stops at its next pass.
    if crate::restart::requested() {
        return Err(Outcome::Cancelled(Cancel::Restart));
    }
    if yield_active() {
        return Err(Outcome::Cancelled(Cancel::Yield));
    }
    if MQTT_READINGS.rev() != rev {
        return Err(Outcome::Settings);
    }
    let no_memory = || Outcome::Failed(ErrorKind::NoMemory);
    let buffers = Buffers::take(encrypted).ok_or_else(no_memory)?;
    let storage = try_buffer(MQTT_RX + MQTT_TX).ok_or_else(no_memory)?;
    Ok(Memory {
        _held: Held::new(buffers.bytes() + storage.len()),
        buffers,
        storage,
    })
}

/// The end of the admission of an encrypted session, which holds its memory as long as it lasts: with
/// what its handshake takes, it leaves a page what it needs to be served, and an Off enough to be stored
/// within 5,000 ms, which the charger gets before (`m6-mqtt-tls` D7).
fn leaves_the_reserve() -> bool {
    crate::heap::free() >= HEAP_RESERVE_HELD_BYTES + tls::handshake_bytes() + CERTIFICATE_MAX
}

/// What the session future takes in: a copy of the stored settings, the rev read before them, the
/// resolved broker, the `minimq` buffer and what the task keeps.
struct Args<'a> {
    settings: MqttSettings,
    rev: u32,
    broker: IpEndpoint,
    storage: &'a mut [u8],
    kept: &'a mut Kept,
}

/// An admitted attempt, clear or encrypted.
struct Running<'a> {
    future: Pin<Box<dyn Future<Output = Outcome> + 'a>>,
    _held: Held,
}

/// The attempt in a heap block of its own.
fn boxed<'a, F: Future<Output = Outcome> + 'a>(
    args: Args<'a>,
    make: impl FnOnce(Args<'a>) -> F,
) -> Option<Running<'a>> {
    let future = try_box_with(args, make).ok()?;
    Some(Running {
        future: Box::into_pin(future),
        _held: Held::new(size_of::<F>()),
    })
}

/// One attempt: resolve, admit, connect, run the session, and tear it down in order (module doc).
async fn attempt(stack: Stack<'static>, kept: &mut Kept) -> Outcome {
    update_status(|s| s.connected_since_ms = None);
    // The rev first: the settings below are then at least as new as the rev (a change between the
    // two can only make the session's writes stale, never the reverse).
    let rev = MQTT_READINGS.rev();
    let Some((host, port)) = read_config(|c| (c.mqtt().host.clone(), c.mqtt().port)) else {
        return Outcome::Failed(ErrorKind::Protocol);
    };
    let address = match select(watch(stack, rev), resolve(stack, &host)).await {
        Either::First(cancel) => return Outcome::Cancelled(cancel),
        Either::Second(Ok(address)) => address,
        Either::Second(Err(kind)) => return Outcome::Failed(kind),
    };
    drop(host);

    // From here to the first `.await` below is the synchronous admission step.
    let Some(settings) = read_config(|c| c.mqtt().clone()) else {
        return Outcome::Failed(ErrorKind::Protocol);
    };
    let tls = settings.tls;
    let mut memory = match admit(rev, tls) {
        Ok(memory) => memory,
        Err(outcome) => return outcome,
    };
    let (tcp, records) = memory.buffers.split();
    let mut socket = TcpSocket::new(stack, tcp.rx, tcp.tx);
    socket.set_timeout(Some(SOCKET_TIMEOUT));
    let args = Args {
        settings,
        rev,
        broker: IpEndpoint::new(address, port),
        storage: &mut memory.storage,
        kept,
    };
    // With the option there are records, and no way to a clear session. A refusal drops `args`; what
    // `admit` took goes back as the scope ends.
    let Some(mut running) = (match records {
        None => boxed(args, |args| clear(&mut socket, args)),
        Some(records) => boxed(args, |args| encrypted(&mut socket, records, args))
            .filter(|_| leaves_the_reserve()),
    }) else {
        return Outcome::Failed(ErrorKind::NoMemory);
    };
    #[cfg(feature = "test-hooks")]
    info!("mqtt: session holds {} B", held_bytes());
    // A broker that makes Nova reset is not tried again at once by the next start (`m6-mqtt-tls` D6).
    mark_attempt(tls);
    // The first `.await` of the admitted attempt.
    let outcome = match select(watch(stack, rev), running.future.as_mut()).await {
        Either::First(cancel) => Outcome::Cancelled(cancel),
        Either::Second(end) => end,
    };
    // Teardown, in order (F8): the future first, then the socket (RST out), then the memory.
    drop(running);
    tls::reset(socket).await;
    // A13: the CONNECT with the broker password sat in both.
    wipe(&mut memory.storage);
    memory.buffers.wipe();
    mark_attempt(false);
    outcome
}

/// A clear connection, then the session.
///
/// Like [`encrypted`], not an `async fn`, whose future would hold its arguments twice.
#[expect(clippy::manual_async_fn)]
fn clear<'a>(
    socket: &'a mut TcpSocket<'_>,
    mut args: Args<'a>,
) -> impl Future<Output = Outcome> + 'a {
    async move {
        match connect(socket, args.broker).await {
            Ok(()) => session(Link::Clear(socket), &mut args).await,
            Err(kind) => Outcome::Failed(kind),
        }
    }
}

/// An encrypted connection, then the session, which the broker sees nothing of before it is verified
/// (`m6-mqtt-tls` D3 to D5). The certificate is read after the rev, so a change of it ends the attempt.
/// Before the connection: with a damaged one, none is opened.
#[expect(clippy::manual_async_fn)]
fn encrypted<'a>(
    socket: &'a mut TcpSocket<'_>,
    records: Records<'a>,
    mut args: Args<'a>,
) -> impl Future<Output = Outcome> + 'a {
    async move {
        let certificate = match broker_certificate::stored().await {
            Ok(certificate) => certificate,
            Err(kind) => return Outcome::Failed(kind),
        };
        if let Err(kind) = connect(socket, args.broker).await {
            return Outcome::Failed(kind);
        }
        let mut connection = tls::connection(socket, records);
        if let Err(kind) = verify(&mut connection, &args.settings.host, certificate).await {
            return Outcome::Failed(kind);
        }
        // A certificate under way to the flash, or out of it: this broker was perhaps accepted with the
        // former one. The next attempt waits for the end of it.
        if broker_certificate::changing() {
            return Outcome::Settings;
        }
        session(Link::Encrypted(&mut connection.tls), &mut args).await
    }
}

/// The handshake, against the stored certificate alone, or without one against the authorities of the
/// image (`m6-mqtt-tls` D1). The certificate and the box of the handshake are back in the heap after it.
async fn verify(
    connection: &mut tls::Connection<'_, '_>,
    host: &str,
    certificate: Option<Stored>,
) -> Result<(), ErrorKind> {
    let _held = Held::new(tls::handshake_bytes());
    let der: CertificateDer;
    let anchor;
    let trust = match &certificate {
        Some(stored) => {
            der = stored.der.as_slice().into();
            anchor = authority(&der);
            Trust::stored(&stored.der, &anchor)
        }
        None => Trust {
            authorities: &LETS_ENCRYPT,
            certificate: None,
        },
    };
    // A burst of messages in one record could be larger than the reception buffer (D7).
    connection.tls.ask_small_records();
    connection
        .handshake(host, trust)
        .await
        .map_err(|error| match error {
            tls::Error::Busy | tls::Error::NoMemory => ErrorKind::NoMemory,
            tls::Error::ClockNotSet => ErrorKind::ClockNotSet,
            tls::Error::Timeout => ErrorKind::Timeout,
            tls::Error::Certificate(_) => ErrorKind::TlsCertificate,
            tls::Error::Handshake(_) => ErrorKind::TlsHandshake,
        })
}

async fn connect(socket: &mut TcpSocket<'_>, broker: IpEndpoint) -> Result<(), ErrorKind> {
    match with_timeout(STEP_TIMEOUT, socket.connect(broker)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_)) => Err(ErrorKind::Tcp),
        Err(_) => Err(ErrorKind::Timeout),
    }
}

async fn resolve(stack: Stack<'static>, host: &str) -> Result<IpAddress, ErrorKind> {
    // An IPv4 literal needs no lookup: embassy-net answers it from the name itself.
    match with_timeout(STEP_TIMEOUT, stack.dns_query(host, DnsQueryType::A)).await {
        Ok(Ok(found)) => found.first().copied().ok_or(ErrorKind::Dns),
        Ok(Err(_)) | Err(_) => Err(ErrorKind::Dns),
    }
}

/// The kind of a client error, for the status and the backoff. `refused_auth` is the CONNACK
/// reason codes 0x86 and 0x87 (`connack_error`, one table for both protocols). The refusal of a
/// measurement topic ends the session with the same reason code (0x87), so it shows as
/// `refused`. That of an optional subscription never comes here ([`Optional`]).
fn kind_of(e: &MqError<TlsError>) -> ErrorKind {
    match e {
        // As a packet too large.
        MqError::Transport(TlsError::InsufficientSpace) => ErrorKind::Protocol,
        MqError::Peer(PeerError::Rejected(reason)) => {
            connack_error(u8::from(*reason)).unwrap_or(ErrorKind::Refused)
        }
        MqError::Transport(_) | MqError::Disconnected | MqError::WriteZero => ErrorKind::Tcp,
        _ => ErrorKind::Protocol,
    }
}

/// `kind_of`, and a count for the packets the dropped counters name `oversized`. minimq 0.13.6 reports an
/// inbound packet over its `rx` buffer as `MalformedPacket`, i.e. `PeerError::InvalidPacket`
/// (`de/packet_reader.rs`, `receive_buffer`), and gives the caller nothing to tell it from a packet
/// that is malformed for another reason, so the count covers both (design A19, D5). Under MQTT 3.1.1
/// the broker is not told the 512 B bound; under MQTT 5 it withholds larger packets, so there it is a
/// broker that sent one anyway or sent garbage. `ResourceError::PacketTooLarge` is not counted: minimq
/// raises it for outbound packets only. Counted too: a TLS record larger than the reception buffer, from a
/// broker that ignores the size asked for (`m6-mqtt-tls` D7).
fn counted_kind(e: &MqError<TlsError>) -> ErrorKind {
    if matches!(
        e,
        MqError::Peer(PeerError::InvalidPacket) | MqError::Transport(TlsError::InsufficientSpace)
    ) {
        MQTT_READINGS.count_oversized();
    }
    kind_of(e)
}

/// `<base>/<suffix>`, within the 64 B of the string.
fn topic_under(base: &str, suffix: &str) -> String<64> {
    let mut t = String::new();
    // Cannot overflow: base <= 32 and every suffix <= 26 bytes.
    let _ = write!(t, "{base}/{suffix}");
    t
}

/// What a session needs to handle a message. One per session, for every place that receives: `rx`
/// holds the live-seen bits (I13).
struct Inbox<'a> {
    rx: SessionRx,
    topics: heapless::Vec<(&'a str, Quantity), { Quantity::COUNT }>,
    base_topic: &'a str,
    /// The option, with which `homeassistant/status` is a known topic.
    home_assistant: bool,
    /// The announcements, which a start of Home Assistant asks for again.
    pass: Pass,
}

impl<'a> Inbox<'a> {
    /// The topic of a value that has one.
    fn topic_of(&self, quantity: Quantity) -> &'a str {
        self.topics
            .iter()
            .find(|(_, of)| *of == quantity)
            .map_or("", |(topic, _)| *topic)
    }
}

/// Handles one message, a command to its outcome: a few ms, `api::queue::REPLY_TIMEOUT_MS` and
/// 50 ms at worst, with the control loop stalled. Meanwhile the messages wait in TCP.
///
/// `true`: a command was accepted, and the setting topics are to be looked at now.
async fn receive(inbox: &mut Inbox<'_>, kept: &mut Kept, msg: InboundPublish<'_>) -> bool {
    if inbox.home_assistant && msg.topic() == HOME_ASSISTANT_STATUS {
        inbox
            .pass
            .home_assistant_status(msg.payload(), msg.retained());
        return false;
    }
    let message = Message {
        topic: msg.topic(),
        payload: msg.payload(),
        retained: msg.retained(),
    };
    let now = now_ms();
    let limit = published_session_limit();
    match kept
        .commands
        .admit(&MQTT_READINGS, inbox.base_topic, &message, limit, now)
    {
        Admission::NotACommand => {
            let dispatched = dispatch(
                &MQTT_READINGS,
                &mut inbox.rx,
                &inbox.topics,
                message.topic,
                message.payload,
                message.retained,
                now,
            );
            // Its subscription was accepted after all, too late to be waited for.
            if let Dispatched::Stored(quantity) = dispatched {
                update_status(|s| s.vehicle_refused &= !(1 << quantity.index()));
            }
            #[cfg(feature = "test-hooks")]
            if TRACE.load(Ordering::Relaxed) {
                let payload = core::str::from_utf8(message.payload).unwrap_or("?");
                info!("mqtt: decoded {payload}");
            }
        }
        Admission::Settled => {}
        // No `.await` since the admission, which read the stored revision (INV6).
        Admission::Submit(admitted) => {
            let (command, sent) = admitted.into_parts();
            let outcome = command_path::submit(command).await;
            if kept.commands.answered(sent, outcome) {
                kept.scheduler.free_settings();
                return true;
            }
        }
    }
    false
}

/// A subscription that the broker may refuse, or leave without an answer for [`STEP_TIMEOUT`]: the
/// session goes on, and asks again only in the next one (`m3-mqtt-discovery` D5). An acceptance that
/// comes later still counts: its messages are handled like any other, and commands are no longer
/// said refused.
#[derive(Clone, Copy)]
enum Optional {
    /// `<base>/set/+`.
    Commands,
    /// `homeassistant/status`.
    HomeAssistant,
    /// The topic of the overrun signal (`m5-overrun-signal` D1): optional, so that a broker that
    /// refuses it does not cost load shedding its readings.
    Overrun,
    /// The topic of a value of the car (`m3-vehicle-data` D1).
    Vehicle(Quantity),
}

/// Every payload Nova publishes: one type, so that the client's publish path exists once
/// (`m3-mqtt-discovery` D2).
enum Payload<'a> {
    Bytes(&'a [u8]),
    /// A state topic, observed and written in one synchronous step straight into the transmit
    /// arena: nothing of the observation is held across the publish.
    State {
        topic: Topic,
        scheduler: &'a mut Scheduler,
        /// [`Pass::current_limit_max_ma`].
        max_ma: Option<u32>,
    },
    Refusal(&'a Refusal),
    /// The announcement of an entity, or nothing, which removes it. Written like a state topic.
    Announcement {
        step: Step,
        pass: &'a mut Pass,
        host: &'static str,
        base_topic: &'a str,
    },
}

impl ToPayload for Payload<'_> {
    type Error = ();

    fn serialize(self, buf: &mut [u8]) -> Result<usize, ()> {
        match self {
            Payload::Bytes(bytes) => bytes.serialize(buf),
            Payload::State {
                topic,
                scheduler,
                max_ma,
            } => {
                let now = now_ms();
                let mut observation = observation_now(now).ok_or(())?;
                observation.current_limit_max_ma = max_ma;
                let mut w = SliceWriter::new(buf);
                scheduler
                    .write(topic, now, &observation, &mut w)
                    .map_err(|_| ())?;
                Ok(w.written())
            }
            Payload::Refusal(refusal) => {
                let mut w = SliceWriter::new(buf);
                refusal.write(&mut w).map_err(|_| ())?;
                Ok(w.written())
            }
            Payload::Announcement {
                step,
                pass,
                host,
                base_topic,
            } => {
                let device = Device {
                    mac: base_mac(),
                    host,
                    base_topic,
                    version: split_version(crate::NOVA_VERSION).0,
                };
                let mut w = SliceWriter::new(buf);
                pass.write(step, &device, &mut w).map_err(|_| ())?;
                Ok(w.written())
            }
        }
    }
}

/// What `minimq` runs on. One type with two cases, and not a parameter of the functions below, so that the
/// client is built once (28,896 B, `m6-mqtt-tls` C5).
enum Link<'a, 't, 's> {
    Clear(&'a mut TcpSocket<'s>),
    /// The broker is verified: `tls_client` carries nothing before.
    Encrypted(&'a mut Stream<'t, 's>),
}

type Client<'a, 'b, 'l, 't, 's> = minimq::Connection<'a, 'b, Link<'l, 't, 's>>;

impl ErrorType for Link<'_, '_, '_> {
    type Error = TlsError;
}

fn lost(error: tcp::Error) -> TlsError {
    TlsError::Io(error.kind())
}

// A dropped call loses nothing in either case (module doc, "Cancellation").
impl Read for Link<'_, '_, '_> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, TlsError> {
        match self {
            Link::Clear(socket) => socket.read(buf).await.map_err(lost),
            Link::Encrypted(tls) => tls.read(buf).await,
        }
    }
}

impl Write for Link<'_, '_, '_> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, TlsError> {
        match self {
            Link::Clear(socket) => socket.write(buf).await.map_err(lost),
            Link::Encrypted(tls) => tls.write(buf).await,
        }
    }

    async fn flush(&mut self) -> Result<(), TlsError> {
        match self {
            Link::Clear(socket) => socket.flush().await.map_err(lost),
            Link::Encrypted(tls) => tls.flush().await,
        }
    }
}

/// The session on an open connection: CONNECT with the will, one SUBSCRIBE per configured topic, then the
/// receive and publish loop, in which `online` follows the first round of values and the optional
/// subscriptions follow `online`. Returns only [`Outcome::Failed`] or [`Outcome::Settings`].
async fn session(link: Link<'_, '_, '_>, args: &mut Args<'_>) -> Outcome {
    let (s, rev) = (&args.settings, args.rev);
    let kept = &mut *args.kept;
    // `attempt` read `rev` before the settings copy this session runs on (I1): a store between the
    // two only makes every write of this session stale, and refuses its commands (INV6). The same
    // for the vehicle settings. Above `inbox`, which borrows their topics.
    let vehicle = read_config(|c| c.vehicle().clone()).unwrap_or_default();
    let mut inbox = Inbox {
        rx: SessionRx::new(rev, s.measurements.use_retained),
        topics: heapless::Vec::new(),
        base_topic: &s.base_topic,
        home_assistant: s.home_assistant,
        pass: Pass::new(s.home_assistant, s.accept_commands),
    };
    kept.commands.start_session(rev, s.accept_commands);

    let availability = topic_under(&s.base_topic, "availability");
    let Ok(will) = Will::new(&availability, b"offline", &[]) else {
        return Outcome::Failed(ErrorKind::Protocol);
    };
    let protocol = match s.protocol {
        MqttProtocol::V5 => Protocol::V5,
        MqttProtocol::V3_1_1 => Protocol::V3_1_1 {
            clean_session: true,
        },
    };
    let config = ConfigBuilder::from_buffer(args.storage, MQTT_RX)
        .and_then(|c| c.client_id(&s.client_id))
        .map(|c| c.keepalive_interval(KEEPALIVE_S).protocol(protocol))
        .and_then(|c| c.will(will.retained()))
        .and_then(|c| {
            if s.user.is_empty() {
                Ok(c)
            } else {
                c.auth(&s.user, s.password.expose())
            }
        });
    let Ok(config) = config else {
        return Outcome::Failed(ErrorKind::Protocol);
    };
    let mut client = Session::new(config);
    let mut conn = match with_timeout(STEP_TIMEOUT, client.connect(link)).await {
        Ok(Ok(conn)) => conn,
        Ok(Err(e)) => return Outcome::Failed(kind_of(&e)),
        Err(_) => return Outcome::Failed(ErrorKind::Timeout),
    };

    for ((_, topic), quantity) in s.topics().into_iter().zip(Quantity::ALL) {
        if !topic.is_empty() {
            // Cannot fail: no more topics than quantities.
            let _ = inbox.topics.push((topic, quantity));
        }
    }

    // One SUBSCRIBE per topic, each waited for (a retained replay may arrive meanwhile: stored
    // marked retained or dropped and counted by `dispatch`, I1, I12, I13).
    let mut next = 0;
    while let Some(&(topic, _)) = inbox.topics.get(next) {
        next += 1;
        let op = match subscribe(&mut conn, TopicFilter::new(topic)).await {
            Ok(op) => op,
            Err(kind) => return Outcome::Failed(kind),
        };
        let deadline = Instant::now() + STEP_TIMEOUT;
        let mut returns = 0u8;
        while conn.is_pending(&op) {
            let left = deadline.saturating_duration_since(Instant::now());
            match with_timeout(left, conn.poll()).await {
                Ok(Ok(Some(msg))) => {
                    receive(&mut inbox, kept, msg).await;
                }
                Ok(Ok(None)) => {}
                Ok(Err(e)) => return Outcome::Failed(counted_kind(&e)),
                Err(_) => return Outcome::Failed(ErrorKind::Timeout),
            }
            returns += 1;
            if returns >= TURN {
                returns = 0;
                yield_now().await;
            }
        }
    }

    // The overrun signal, then the topics of the car, only known from here on: their subscriptions
    // are optional, so they are not part of the loop above, which ends the session for one refusal.
    let signal = s.measurements.overrun.topic.as_str();
    if !signal.is_empty() {
        // Cannot fail, as above.
        let _ = inbox.topics.push((signal, Quantity::GridOverrun));
    }
    let vehicle_start = inbox.topics.len();
    for ((_, topic), quantity) in vehicle.topics().into_iter().zip(Quantity::VEHICLE) {
        if !topic.is_empty() {
            // Cannot fail: no more topics than quantities.
            let _ = inbox.topics.push((topic, quantity));
        }
    }
    let mut vehicle_topics = vehicle_start..inbox.topics.len();

    kept.scheduler.reset();
    update_status(|st| {
        st.state = ConnectionState::Connected;
        st.connected_since_ms = Some(now_ms());
        st.commands_refused = false;
        st.vehicle_refused = 0;
    });
    info!("mqtt: connected");

    // Sent from the loop below, so that measurements keep coming while they wait for an answer.
    // The signal first: it is the one that protects the supply.
    let mut to_ask = [
        (!signal.is_empty(), Optional::Overrun),
        (s.accept_commands, Optional::Commands),
        (s.home_assistant, Optional::HomeAssistant),
    ]
    .into_iter()
    .filter_map(|(on, optional)| on.then_some(optional));
    // The one that waits for its answer, and until when.
    let mut asked: Option<(Optional, Op, Instant)> = None;
    // The subscription to the commands, given up without an answer.
    let mut given_up: Option<Op> = None;

    // When `online` goes out at the latest; `None` once it is out.
    let mut online_by = Some(Instant::now() + ONLINE_WAIT);
    // Nothing is due before `look_at`, and nothing goes out before `publish_after`.
    let mut look_at = Instant::now();
    // The settings changed by the last accepted command are due at the latest then.
    let mut answer_by = Instant::now();
    let mut publish_after = Instant::now();
    let mut turn = 0u8;
    loop {
        if closing(rev) {
            // New settings or a factory reset: `offline` on this session's base topic, then a
            // normal DISCONNECT, so the broker sends no will (D3). `watch` cuts this at the grace.
            close_in_order(&mut conn, &availability).await;
            return Outcome::Settings;
        }
        let due = online_by.map_or(look_at, |by| look_at.min(by));
        let publish_at = due.max(publish_after);
        let mut refused = false;
        // `poll()` comes first: while it has a message, nothing else is taken. It is `poll()` and
        // not `drive()` that reads the socket (A24).
        let publish = match select3(conn.poll(), Timer::at(publish_at), SESSION_WAKE.wait()).await {
            Either3::First(Ok(msg)) => {
                if let Some(msg) = msg
                    && receive(&mut inbox, kept, msg).await
                {
                    // Never later than it was: commands without end must not hold a publish back.
                    look_at = look_at.min(Instant::now());
                    answer_by = Instant::now() + FREED_INTERVAL;
                }
                turn += 1;
                // Reading has not paused since `publish_at`: a pause would have let the timer win.
                let now = Instant::now();
                now >= publish_at + READ_MAX
                    || online_by.is_some_and(|by| now >= by.max(publish_after))
            }
            // Of an optional subscription: the others were all answered, and nothing published at
            // QoS 0 is. The client goes on (A17).
            Either3::First(Err(MqError::Peer(PeerError::Rejected(_)))) => {
                refused = true;
                false
            }
            Either3::First(Err(e)) => return Outcome::Failed(counted_kind(&e)),
            Either3::Second(()) => true,
            Either3::Third(()) => false,
        };
        if turn >= TURN {
            turn = 0;
            yield_now().await;
        }
        // `poll()` returns after each answer, so `refused` is about the only operation it settled.
        if let Some(op) = given_up
            && !conn.is_pending(&op)
        {
            given_up = None;
            if !refused {
                update_status(|st| st.commands_refused = false);
                info!("mqtt: commands accepted late");
            }
        }
        if let Some((optional, op, until)) = asked {
            let pending = conn.is_pending(&op);
            if !pending || Instant::now() >= until {
                // Not after a store, whose answer shows the settings of the next session.
                if (pending || refused) && !closing(rev) {
                    set_refused(optional);
                }
                if pending && matches!(optional, Optional::Commands) {
                    given_up = Some(op);
                }
                asked = None;
                look_at = Instant::now();
            }
        }
        if !publish {
            continue;
        }
        if online_by.is_none() && asked.is_none() {
            let optional = to_ask.next().or_else(|| {
                // The announcements do not wait for the topics of the car.
                inbox.pass.subscriptions_answered();
                let (_, quantity) = inbox.topics.get(vehicle_topics.next()?)?;
                Some(Optional::Vehicle(*quantity))
            });
            if let Some(optional) = optional {
                let commands = topic_under(&s.base_topic, FILTER_SUFFIX);
                let filter = match optional {
                    Optional::Commands => command_filter(&commands, s.protocol),
                    Optional::HomeAssistant => TopicFilter::new(HOME_ASSISTANT_STATUS),
                    Optional::Overrun => TopicFilter::new(signal),
                    Optional::Vehicle(quantity) => TopicFilter::new(inbox.topic_of(quantity)),
                };
                match subscribe(&mut conn, filter).await {
                    Ok(op) => asked = Some((optional, op, Instant::now() + STEP_TIMEOUT)),
                    Err(kind) => return Outcome::Failed(kind),
                }
                publish_after = Instant::now() + PUBLISH_GAP;
                continue;
            }
        }
        let looked_at = Instant::now();
        let sent = match next_message(kept, &mut inbox.pass, online_by) {
            None => {
                look_at = if looked_at < answer_by {
                    answer_by.min(looked_at + ANSWER_TICK)
                } else {
                    looked_at + LOOK_TICK
                };
                continue;
            }
            Some(Next::Online) => {
                online_by = None;
                let payload = Payload::Bytes(b"online");
                send(&mut conn, &availability, payload, true).await
            }
            Some(Next::Refusal(refusal)) => {
                let name = topic_under(&s.base_topic, REFUSED_SUFFIX);
                send(&mut conn, &name, Payload::Refusal(&refusal), false).await
            }
            Some(Next::Value(topic)) => {
                let name = topic_under(&s.base_topic, topic.suffix());
                let payload = Payload::State {
                    topic,
                    scheduler: &mut kept.scheduler,
                    max_ma: inbox.pass.current_limit_max_ma(),
                };
                send(&mut conn, &name, payload, topic.retained()).await
            }
            Some(Next::Announcement(step)) => {
                let name = step.topic(base_mac());
                let payload = Payload::Announcement {
                    step,
                    pass: &mut inbox.pass,
                    host: kept.host,
                    base_topic: &s.base_topic,
                };
                send(&mut conn, &name, payload, true).await
            }
        };
        if let Err(kind) = sent {
            return Outcome::Failed(kind);
        }
        publish_after = Instant::now() + PUBLISH_GAP;
    }
}

/// The message to publish now.
enum Next {
    Online,
    Refusal(Refusal),
    Announcement(Step),
    Value(Topic),
}

/// `online` once every value of the session's first round is out, or at `online_by` (`None`: it is
/// out already); else a refused command, but never two in a row while a value or an announcement is
/// due; else `status` when it is due; else an announcement, never two in a row either while a value
/// is due; else the next value due. Asked at least once per [`LOOK_TICK`], which starts a pass that
/// had to wait. Synchronous, and never inlined: the observation, which holds the whole state
/// document, enters neither the session future nor the frame of its poll.
#[inline(never)]
fn next_message(kept: &mut Kept, pass: &mut Pass, online_by: Option<Instant>) -> Option<Next> {
    let now = now_ms();
    if pass.repeat_due(now) {
        kept.scheduler.repeat();
    }
    let mut observation = observation_now(now);
    if let Some(o) = &mut observation {
        o.current_limit_max_ma = pass.current_limit_max_ma();
    }
    if let Some(by) = online_by
        && (Instant::now() >= by
            || observation
                .as_ref()
                .is_some_and(|o| kept.scheduler.round_complete(o)))
    {
        return Some(Next::Online);
    }
    let value = observation
        .as_ref()
        .and_then(|o| kept.scheduler.next_due(now, o));
    // Without a snapshot, a refusal is all that can go out.
    let other_due = value.is_some() || (observation.is_some() && pass.under_way());
    if let Some(refusal) = kept.commands.next_refusal(now, other_due) {
        return Some(Next::Refusal(refusal));
    }
    if value != Some(Topic::Status)
        && let Some(o) = &observation
        && let Some(step) = pass.next_step(&mut kept.announced, now, o, value.is_some())
    {
        return Some(Next::Announcement(step));
    }
    value.map(Next::Value)
}

/// The filter of the commands. MQTT 5 is asked to keep the retain flag of the publisher (Retain As
/// Published), so that a command published with it is dropped even when it arrives live, as from a
/// bridge that reconnects (`m3-mqtt-discovery` A8). 3.1.1 has no such option: `minimq` refuses it.
fn command_filter(filter: &str, protocol: MqttProtocol) -> TopicFilter<'_> {
    let options = match protocol {
        MqttProtocol::V5 => SubscriptionOptions::default().retain_as_published(),
        MqttProtocol::V3_1_1 => SubscriptionOptions::default(),
    };
    TopicFilter::new(filter).options(options)
}

/// One SUBSCRIBE sent; its answer comes with a later `poll()`.
async fn subscribe(
    conn: &mut Client<'_, '_, '_, '_, '_>,
    filter: TopicFilter<'_>,
) -> Result<Op, ErrorKind> {
    match with_timeout(WRITE_TIMEOUT, conn.subscribe(&[filter], &[])).await {
        Ok(Ok(op)) => Ok(op),
        Ok(Err(e)) => Err(kind_of(&e)),
        Err(_) => Err(ErrorKind::Timeout),
    }
}

/// One publish, bounded: a failure or a timeout ends the session (a dropped `publish()` leaves the
/// client unusable). A message that does not fit is skipped (`m3-mqtt-discovery` D2).
async fn send(
    conn: &mut Client<'_, '_, '_, '_, '_>,
    topic: &str,
    payload: Payload<'_>,
    retain: bool,
) -> Result<(), ErrorKind> {
    let mut message = Publication::new(topic, payload);
    if retain {
        message = message.retain();
    }
    #[cfg(feature = "test-hooks")]
    let started = Instant::now();
    let sent = match with_timeout(WRITE_TIMEOUT, conn.publish(message)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(PubError::Payload(()))) => {
            warn!("mqtt: {topic} skipped");
            Ok(())
        }
        Ok(Err(PubError::Session(e))) => Err(kind_of(&e)),
        Err(_) => Err(ErrorKind::Timeout),
    };
    #[cfg(feature = "test-hooks")]
    {
        if TRACE.load(Ordering::Relaxed) {
            info!("mqtt: published in {} us", started.elapsed().as_micros());
        }
        let delay = ACK_DELAY_MS.load(Ordering::Relaxed);
        if delay > 0 {
            Timer::after(Duration::from_millis(u64::from(delay))).await;
        }
    }
    sent
}

/// `offline`, retained, on the old base topic, then DISCONNECT. If `offline` is not out in time the
/// client may be unusable: no DISCONNECT, the caller's abort lets the broker publish the will.
async fn close_in_order(conn: &mut Client<'_, '_, '_, '_, '_>, availability: &str) {
    let offline = Publication::new(availability, Payload::Bytes(b"offline")).retain();
    if matches!(
        with_timeout(OFFLINE_TIMEOUT, conn.publish(offline)).await,
        Ok(Ok(_))
    ) {
        let _ = conn.disconnect().await;
    }
}

/// The values of `GET /api/v1/state`, from the same sources, with the station's signal of
/// `GET /api/v1/info`. One synchronous step. `None` when there is no snapshot yet or no config:
/// nothing is published (a missing meter must not read as 0 Wh). Not inlined: the snapshot, the
/// views and the context stay out of the frame of the publish.
#[inline(never)]
fn observation_now(now: u64) -> Option<Observation> {
    let published = published_state()?;
    let ctx = state_context(&published).ok()?;
    let snapshot = published.snapshot;
    let schedule = read_config(|c| *c.schedule())?;
    Some(observe(
        &snapshot,
        now,
        &ctx,
        &schedule,
        unix_s(),
        station_rssi_dbm(),
    ))
}
