//! The event stream `/api/v1/events` (change `m1-firmware-integration`, task 5.8, design D6): the
//! `events` task, the hub, and the WebSocket session that runs in the HTTP connection task which
//! took the upgrade.
//!
//! Ownership (design D3, D6): the `api::ws::Hub` is created once at boot on the heap and shared by
//! reference between the `events` task and the HTTP connection tasks, all on the core-0 executor;
//! no hub borrow spans an `.await`, so its `RefCell` is never borrowed twice. Core 1 feeds
//! `EVENTS`; the `events` task is the only fan-out (`Hub::push_event`) and then raises the `WAKE`
//! signal of every slot. Each session holds its `api::ws::Client` for its whole life, so every exit
//! (a closed or reset socket, a missed write deadline, a dropped connection future) frees its slot.
//! Nothing survives a reboot: a reconnecting client starts with a complete state.
//!
//! A session: `Hub::admit` before the upgrade (503 `too_many_clients` with four clients, or with
//! one through the access point, whose second connection stays free for commands; 503 `busy`
//! without memory), then a loop that sends everything `Client::poll` renders, flushing each
//! message, and polls again at the first of its 500 ms timer (independent of core 1: a stalled
//! core is shown as unknown by polling its old snapshot) and its wake signal; client frames in
//! between are handled without a poll. Client frames: close is answered and ends the session, ping
//! is answered with a pong, a complete text frame goes to `api::ws::Session::on_client_frame` (a
//! console subscription sets the session's cursor, `m1-debug-console` D2; anything else is
//! ignored), every other frame is ignored, one over 125 B closes with 1009
//! (`api::ws::client_frame`), and a frame that has started must be complete within `FRAME_READ`.
//!
//! Write bounds (spec `http-server` "Slow peers are cut off"): picoserve hands the session the same
//! writer as any response, picoserve's timeout per write call over `http_socket::GuardedSocket`,
//! whose clock starts at the first write of a message and is cleared only by the flush that ends it.
//! So a message whose first kilobyte is not written and acknowledged within 2 s, or a further one
//! within 4 s, resets the connection; a client frame
//! never clears that clock (reads do not touch the writer), so a peer that sends a frame every
//! under 2 s while it drips its window open is still cut (task 5.1 review). No extra timeout is
//! needed around a send.
//!
//! Memory (design D14): an idle connection task pays nothing for this. The session buffer (one
//! message out, one client frame in) is taken through the HTTP free-heap floor at admission, and
//! the whole upgrade branch (the handshake, the 101 answer and the session loop) runs as one future
//! on the heap, so the nine connection task futures, which are static, do not grow by it. Every
//! one of these allocations is fallible and floor-checked (`http::try_box_with`): without memory
//! the client gets 503 `busy`, never the allocation error handler's reset.

use alloc::boxed::Box;
use alloc::vec::Vec as HeapVec;
use api::error::ApiError;
use api::ws::{
    self, CLOSE_TOO_BIG, Client, ClientAction, FRAME_BUF, Hub, Interface, MAX_CLIENT_FRAME,
};
use core::pin::Pin;
use core::sync::atomic::Ordering;
use embassy_futures::select::select;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use evse_core::charger::EventKind;
use log::info;
use picoserve::ResponseSent;
use picoserve::extract::FromRequest;
use picoserve::futures::Either;
use picoserve::io::{Read, Write};
use picoserve::request::{RequestBodyConnection, RequestParts};
use picoserve::response::ws::{
    Control, Data, Opcode, ReadFrameError, SocketRx, SocketTx, WebSocketCallback, WebSocketUpgrade,
};
use picoserve::response::{IntoResponse, ResponseWriter};

use crate::http::{InfoScratch, Shared, state_context, try_box_with, try_buffer};
use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::shared::{EVENTS, published_state};
use crate::status_led;

/// One per hub slot, raised by the `events` task after each fan-out. Latest wins; a stale one only
/// makes the next occupant poll early. Core 0 only, but a static needs a `Sync` signal.
static WAKE: [Signal<CS, ()>; ws::MAX_CLIENTS] = [const { Signal::new() }; ws::MAX_CLIENTS];

/// A client frame that has started must be complete within this (one bound for every peer; the
/// spec has none for client frames). While a frame drips in, that client is not polled.
const FRAME_READ: Duration = Duration::from_secs(2);
const POLL_PERIOD: Duration = Duration::from_millis(ws::POLL_PERIOD_MS);
/// One message out (the largest state frame) and one client frame in.
const SESSION_BUFFER: usize = FRAME_BUF + MAX_CLIENT_FRAME;
/// Most heap the boxed upgrade future (`upgrade`) may take: 1,136 B measured (the `ws: upgrade`
/// line), checked at compile time for each instantiation.
const UPGRADE_STATE_BYTES: usize = 1280;
/// Heap a WebSocket upgrade on a fresh connection holds at its peak (design D7, the read cache's
/// HTTP headroom): the request buffer, the session's buffer and box, and the upgrade future. No
/// reply buffer: `http.rs` takes none for an upgrade.
pub(crate) const UPGRADE_PEAK_BYTES: usize = crate::http::HTTP_BUFFER
    + SESSION_BUFFER
    + core::mem::size_of::<Session>()
    + UPGRADE_STATE_BYTES;

/// The hub, on the heap for the life of the firmware (its sessions hold queues and the last shown
/// state, which would otherwise be static DRAM, design D14). Call once, at boot.
pub fn init() -> &'static Hub {
    Box::leak(Box::new(Hub::new()))
}

/// The only fan-out of charger events (design D6).
#[embassy_executor::task]
pub async fn events_task(hub: &'static Hub) -> ! {
    loop {
        let event = EVENTS.receive().await;
        // What wakes the status LEDs, raised here: `EVENTS` has this one reader.
        if matches!(event.kind, EventKind::Button { .. } | EventKind::Warning(_)) {
            status_led::WAKE.store(true, Ordering::Relaxed);
        }
        hub.push_event(event);
        for wake in &WAKE {
            wake.signal(());
        }
    }
}

/// An admitted client and its buffer. Dropping it frees the slot.
pub struct Session {
    client: Client<'static>,
    buffer: HeapVec<u8>,
    /// For the `info` document of each poll (`Shared::info`).
    shared: &'static Shared,
}

/// Take a hub slot and the session buffer, before the upgrade: 503 `too_many_clients` with four
/// clients (or the access point's one, `api::ws::MAX_AP_CLIENTS`), 503 `busy` when the memory
/// would take the heap under the HTTP floor. Boxed: the connection task's static future holds it
/// across the request handling, nine times over.
pub fn admit(shared: &'static Shared, interface: Interface) -> Result<Box<Session>, ApiError> {
    let client = shared.hub().admit(interface)?;
    let buffer = try_buffer(SESSION_BUFFER).ok_or(ApiError::Busy)?;
    try_box_with(
        Session {
            client,
            buffer,
            shared,
        },
        |session| session,
    )
    .map_err(|_| ApiError::Busy)
}

/// What `upgrade` takes, and gives back when there is no memory for the session's state.
pub struct Upgrade<'a, R: Read, W> {
    pub session: Box<Session>,
    pub parts: RequestParts<'a>,
    pub body: RequestBodyConnection<'a, R>,
    pub response_writer: W,
}

/// The upgrade of an admitted client (101, then the session until the connection ends) as one
/// future on the heap, so the caller's static future keeps only the pointer (module doc); or the
/// arguments back, for a 503 `busy`, when the heap cannot take it above the HTTP floor.
#[allow(clippy::type_complexity)]
pub fn upgrade<'a, R: Read + 'a, W: ResponseWriter<Error = R::Error> + 'a>(
    upgrade: Upgrade<'a, R, W>,
) -> Result<Pin<Box<impl Future<Output = Result<ResponseSent, W::Error>> + 'a>>, Upgrade<'a, R, W>>
{
    let session_state = try_box_with(upgrade, |upgrade| {
        within_upgrade_budget(run_upgrade(upgrade))
    })?;
    info!(
        "ws: upgrade, {} B of session state on the heap",
        core::mem::size_of_val(&*session_state)
    );
    Ok(Box::into_pin(session_state))
}

/// `f`, refused at compile time if it is larger than `UPGRADE_STATE_BYTES` (the heap budget that
/// `UPGRADE_PEAK_BYTES` counts on).
fn within_upgrade_budget<F>(f: F) -> F {
    const {
        assert!(
            core::mem::size_of::<F>() <= UPGRADE_STATE_BYTES,
            "the upgrade future outgrew UPGRADE_STATE_BYTES"
        )
    };
    f
}

async fn run_upgrade<'a, R: Read + 'a, W: ResponseWriter<Error = R::Error> + 'a>(
    upgrade: Upgrade<'a, R, W>,
) -> Result<ResponseSent, W::Error> {
    let Upgrade {
        session,
        parts,
        mut body,
        response_writer,
    } = upgrade;
    let handshake =
        <WebSocketUpgrade as FromRequest<'_, ()>>::from_request(&(), parts, body.body()).await;
    let connection = body.finalize().await?;
    match handshake {
        Ok(handshake) => {
            handshake
                .on_upgrade(*session)
                .write_to(connection, response_writer)
                .await
        }
        // Not reached: `http` checked the same headers before admitting the client.
        Err(rejection) => rejection.write_to(connection, response_writer).await,
    }
}

impl WebSocketCallback for Session {
    async fn run<R: Read, W: Write<Error = R::Error>>(
        mut self,
        rx: SocketRx<R>,
        tx: SocketTx<W>,
    ) -> Result<(), W::Error> {
        let slot = self.client.slot();
        info!("ws {}: connected", slot);
        let ended = serve(&self.client, self.shared, &mut self.buffer, rx, tx).await;
        match &ended {
            Ok(why) => info!("ws {}: closed, {}", slot, why),
            // A missed write deadline is logged by `http_socket` first.
            Err(e) => info!("ws {}: closed, connection error {:?}", slot, e),
        }
        ended.map(|_| ())
    }
}

/// The session loop (module doc). Returns why it ended, or the connection error that ended it (the
/// connection is then reset).
async fn serve<R: Read, W: Write<Error = R::Error>>(
    client: &Client<'_>,
    shared: &'static Shared,
    buffer: &mut [u8],
    mut rx: SocketRx<R>,
    mut tx: SocketTx<W>,
) -> Result<&'static str, W::Error> {
    let (Some(wake), Some((out, frame))) = (
        WAKE.get(client.slot()),
        buffer.split_at_mut_checked(FRAME_BUF),
    ) else {
        // Not reachable: the slot is below `MAX_CLIENTS` and `admit` sized the buffer.
        return Ok("no wake signal or buffer");
    };
    wake.reset();
    loop {
        send_due(client, shared, out, &mut tx).await?;
        // Client frames are handled until the next poll is due (the timer or a wake-up): they never
        // make the session poll, so a chatty client costs no snapshot copy or config read.
        let next_poll = Instant::now() + POLL_PERIOD;
        loop {
            let tick = select(Timer::at(next_poll), wake.wait());
            let Ok(received) = with_timeout(FRAME_READ, rx.next_frame(frame, tick)).await else {
                return Ok("a client frame took over 2 s");
            };
            let action = match received? {
                Either::Second(_) => break,
                Either::First(Ok(f)) => match f.opcode {
                    Opcode::Control(Control::Close) => {
                        tx.close(None).await?;
                        return Ok("by the client");
                    }
                    Opcode::Control(Control::Ping) => {
                        tx.send_pong(frame.get(..f.length).unwrap_or_default())
                            .await?;
                        continue;
                    }
                    // A complete text frame may be a console subscription (`m1-debug-console`
                    // D2); binary, continuation, a fragment and pong change nothing (spec
                    // "Bounded clients"). Over 125 B: 1009.
                    opcode => {
                        let is_text = f.is_final && matches!(opcode, Opcode::Data(Data::Text));
                        client.on_client_frame(is_text, frame.get(..f.length).unwrap_or_default())
                    }
                },
                // Longer than the 125 B buffer: picoserve read the header only.
                Either::First(Err(
                    ReadFrameError::OutOfSpace | ReadFrameError::MessageIsTooLong(_),
                )) => ClientAction::Close,
                Either::First(Err(ReadFrameError::UnexpectedEof)) => {
                    return Ok("connection closed by the client");
                }
            };
            if action == ClientAction::Close {
                tx.close((CLOSE_TOO_BIG, "")).await?;
                return Ok("client frame over 125 B (1009)");
            }
        }
    }
}

/// Send every message the session has due now, each flushed (which is what bounds it, module doc).
async fn send_due<W: Write>(
    client: &Client<'_>,
    shared: &'static Shared,
    out: &mut [u8],
    tx: &mut SocketTx<W>,
) -> Result<(), W::Error> {
    while let Some(len) = render_next(client, shared, out) {
        // `api` writes UTF-8; a failed check sends nothing rather than a broken frame.
        let Some(text) = out.get(..len).and_then(|b| core::str::from_utf8(b).ok()) else {
            return Ok(());
        };
        tx.send_text(text).await?;
        tx.flush().await?;
    }
    Ok(())
}

/// The next message of this client rendered into `out`, at serve time, from the latest snapshot
/// (none before core 1 publishes its first), in the order of `m1-web-ui` D16 with the console
/// message last (`m1-debug-console` D2: a subscribed client, at most one per 500 ms, read from the
/// ring in 256 B pieces of one critical section each). A render that does not fit sends nothing now: the
/// session turns a lost event into a resync state (`api::ws`).
fn render_next(client: &Client<'_>, shared: &'static Shared, out: &mut [u8]) -> Option<usize> {
    let (snapshot, shedding, solar, session_limit, schedule, vehicle) = published_state()?;
    let ctx = state_context(shedding, solar, session_limit, schedule, vehicle).ok()?;
    let now_ms = Instant::now().as_millis();
    // Built by the session only when it renders its `info` (the first, then one per 5 s); the
    // controller strings and the stored SSID are read into `scratch` then, and only then.
    let mut scratch = InfoScratch::default();
    let len = client
        .poll_with_console(
            now_ms,
            &snapshot,
            &ctx,
            || shared.info(&mut scratch),
            &crate::console_path::Source,
            out,
        )
        .ok()
        .flatten()?;
    #[cfg(feature = "test-hooks")]
    note_outdated_state(client.slot(), now_ms, snapshot.read_at_ms, out.get(..len));
    Some(len)
}

/// Test images: log each state sent from a snapshot core 1 stopped refreshing, with its age at serve
/// time (spec `firmware-runtime` "Stalled core seen by a WebSocket client").
#[cfg(feature = "test-hooks")]
fn note_outdated_state(slot: usize, now_ms: u64, read_at_ms: u64, message: Option<&[u8]>) {
    let age_ms = now_ms.saturating_sub(read_at_ms);
    let is_state = message.is_some_and(|m| m.starts_with(b"{\"type\":\"state\""));
    if is_state && age_ms > api::state::SNAPSHOT_MAX_AGE_MS {
        info!("ws {}: state sent on a {} ms old snapshot", slot, age_ms);
    }
}
