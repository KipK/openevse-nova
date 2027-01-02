//! The HTTP server (change `m1-firmware-integration`, task 5.1, design D12): `picoserve` with 7
//! connection tasks on the station stack and 2 on the access point's, one TCP socket each, all
//! served by one router, which is `api`'s pipeline and nothing else.
//!
//! The steps of a request, numbered in `call_path_router_service`, then `serve_here`:
//! 1. **Firmware update**: `/api/v1/installer/firmware` and `/api/v1/installer/firmware/download`,
//!    whatever the method, leave here for `upload.rs` and `download.rs`, before any buffer is taken
//!    (below). So do the routes under `/api/v1/languages/`, for `languages.rs`.
//! 2. **Captive answer**: on the access point, a foreign Host outside the API gets a redirect.
//! 3. **Reply buffer**, from the heap (below); an upgrade of the event stream takes none.
//! 4. **Framing and body**: a body whose length cannot be trusted is 400, one over `MAX_BODY` is left
//!    unread (below); the Host and Origin guard still comes before the 400. A broker certificate, the
//!    one longer body (`api::route::body_limit`), goes to the front of the reply buffer.
//! 5. **UI asset** (task 5.9): a path that names an embedded asset (`assets.rs`) is answered from the
//!    image (gzip, `no-cache`, ETag, 304) after the Host and Origin guard.
//! 6. **Routing**, once: the parts are borrowed into an `api::route::Request` (no picoserve type
//!    reaches `api`) and `api::route::dispatch` gives a `Call` or a refusal. The guard sees a
//!    `HostPolicy` made for the request: the device's current address, the hostname and the extra
//!    host names read once at boot. `api::route` holds the table of routes.
//! 7. **Event stream** (task 5.8, design D6): `Call::Events` takes a hub slot, or is 503.
//! 8. **Handler**: `answer`, one arm for each `Call`. Test images (`test-hooks`, task 5.2) answer
//!    `/debug/...` from `hooks.rs` instead, behind the same guard.
//! 9. **Upgrade** of an admitted event stream: `events.rs` runs the session in this connection task.
//! 10. **The rest of the body** is drained, and the connection closed after a body that was not read
//!     and after a report.
//! 11. **The answer** is written: `Content-Type: application/json`, `Cache-Control: no-store` and,
//!     for 429, `Retry-After`; an error on the path of an asset has the UI's CSP header too.
//! 12. **The token** of a restart or a factory reset is dropped, which acts (below).
//!
//! Memory (design D14): a station task's static part is its two socket buffers (1 KB each way). An
//! access point task holds them, with the rest of its connection, in one heap block while the access
//! point runs (change `m6-ap-memory`, `ap_service`). The request buffer (2048 B: request line,
//! headers and body, design D12) and the reply buffer (the 2944 B `STATE_BUF`, `m1-web-ui` D9) come
//! from the heap while a connection or a request needs them, so the seven idle station tasks cost
//! 7 x 4.3 KB of DRAM and ten busy tasks add at most 10 x 4 KB of heap for as long as their requests
//! last. Without memory, or when a buffer would leave less than 32 KB of free heap (task 5.12), the
//! connection is dropped (request buffer) or answered 503 `busy` (reply buffer); nothing panics.
//!
//! Bounds: the request buffer holds the body too, so there is no second body buffer. A body announced over `MAX_BODY`
//! is not read: `api` is handed a `MAX_BODY + 1` byte slice from flash, so the 413 comes in the
//! guard's own precedence (after 403, 404, 405), and picoserve drains the rest under its 5 s read
//! timeout before it answers. A broker certificate (`m6-mqtt-tls` D3, 2048 B at most) does not fit
//! beside the headers: it takes the first 2048 B of the reply buffer, whose rest holds its short
//! answer, so it takes no more heap than any request and is freed with it on every path. Without
//! that buffer it is 503 `busy`. Headers are not copied: `api` bounds Host, Origin, Authorization and
//! the path itself (a longer one is 403, 401 or 404), so a borrowed slice cannot be cut short and
//! pass. A header sent twice is ambiguous and is treated as unusable, never as the first or the
//! last: a second Host is no Host (403), a second Origin is `null` (403), a second Content-Type is
//! unusable (415), a second Authorization is no token (401 on routes that read it).
//!
//! Timeouts (spec `http-server`): 5 s to the first request line, 1 s on an idle kept-alive
//! connection, 5 s for the rest of a request, 2 s for a response's first kilobyte and 4 s for each
//! further one, 30 s in all (`http_socket.rs`). The
//! socket additionally has picoserve's own keep-alive probe and 45 s idle timeout.
//!
//! Firmware update (changes `m1-ota`, task 3.1, and `m6-github-update`): an upload is taken before
//! `read_body` (its body is an image, not a 1 KB JSON document) and served by `upload.rs`, a download
//! by `download.rs`, each in a heap future of its own: no other route pays for it, nor one of them for
//! the other. Without memory for that future the answer is 503 `busy` after the Host and Origin check,
//! like any refusal.
//!
//! Held tokens (design D12, task 5.7): a 202 of restart or factory reset comes with a
//! `reset_path::Held` that owns the `Restart` token or the `EraseOrder`. It is kept until the
//! response has been written (or its write failed or timed out, or the handler returned early) and
//! dropped then, which requests the restart or orders the erase.
//!
//! Nothing here blocks the control turn (core 1) or holds a lock across an `.await`: the snapshot
//! and the configuration are read in short critical sections (design D3).

use core::net::Ipv4Addr;
use core::pin::Pin;
use core::task::{Context, Poll};

use alloc::alloc::{Layout, alloc};
use alloc::boxed::Box;
use alloc::vec::Vec as HeapVec;
use api::captive::{self, CaptiveAnswer};
use api::command::render_outcome;
use api::error::ApiError;
use api::guard::{HostPolicy, MAX_BODY, MAX_CERTIFICATE_BODY, check_host_origin};
use api::languages::is_language;
use api::mqtt::dispatch::Revisions;
use api::render::{self, ERROR_BUF, Reply, STATE_BUF};
use api::route::{Call, EVENTS_PATH, Request as ApiRequest, body_limit, dispatch};
use api::state::{
    AccessPointLink, ControllerVersion, EnergyView, InfoDoc, LanguageDoc, NetworkView, RfidView,
    SettingsView, StateContext, StationLink, info_doc, state_doc,
};
use api::ws::{self, Hub, Interface};
use config::clock::ClockStatus;
use config::{HISTORY_ROWS, Pages};
use embassy_futures::select::{self, select};
use embassy_net::{Stack, tcp::TcpSocket};
use embassy_time::{Duration, Instant};
use heapless::{String, Vec};
use log::warn;
use picoserve::futures::Either;
use picoserve::io::Read;
use picoserve::request::{Path, ReadAllBodyError, Request, RequestBodyConnection, RequestParts};
use picoserve::response::{IntoResponse, Response, ResponseWriter, StatusCode};
use picoserve::routing::{PathRouterService, ServicePathRouter};
use picoserve::{Config, ResponseSent, Router, Timeouts};
use static_cell::StaticCell;

use crate::ap_service::{self, Service};
use crate::assets::Payload;
use crate::config_task::{read_config, with_config};
use crate::controller_info::{self, ControllerStrings};
use crate::http_socket::{Conn, GuardedSocket, RESPONSE_WRITE};
use crate::net::{AP_HTTP_TASKS, STA_HTTP_TASKS, station_address};
use crate::reset_path::{self, Held};
use crate::shared::{APPLIER, MQTT_READINGS, Published, UNKNOWN_BADGE_AT, published_state};
use crate::{assets, auth, command_path, console_path, events, installer_path, join, revision};
use crate::{ota, pack_path, report_path, schedule_path, sntp, storage, token_path, wifi};
use evse_core::charger::ControllerHealth;
use evse_core::energy::ClosedSession;
use evse_core::language::PACKS_KEPT_MAX;

mod download;
mod languages;
pub(crate) mod upload;

/// Request line, headers and the first bytes of the body (design D12).
pub(crate) const HTTP_BUFFER: usize = 2048;
/// TCP socket buffers of one connection, static (a listening socket needs them): D12's estimate was
/// 1 KB in and 1.5 KB out; the answer is at most the 1.5 KB state document, which goes out in two
/// segments through 1 KB, so the transmit buffer is 1 KB (design D14, task 5.1).
const TCP_RX: usize = 1024;
const TCP_TX: usize = 1024;
const PORT: u16 = 80;
// The write deadline is re-armed per transmit buffer's worth of a response (`http_socket.rs`).
const _: () = assert!(TCP_TX == api::write_bound::WRITE_CHUNK_BYTES);

/// Spec `http-server` "Slow peers are cut off": 5 s, 1 s, 5 s; picoserve's per-write timeout is
/// the 4 s of a further kilobyte, the guarded writer cuts at 2 s, 4 s per kilobyte or 30 s.
static CONFIG: Config = Config::new(Timeouts {
    start_read_request: Duration::from_secs(5),
    persistent_start_read_request: Duration::from_secs(1),
    read_request: Duration::from_secs(5),
    write: RESPONSE_WRITE,
})
.keep_connection_alive();

/// The names the device answers to besides its addresses, read once at boot like the `wifi`,
/// `mdns` and `sntp` tasks read theirs (a staged hostname applies at the next restart, and so do
/// the extra host names, m1-api-v1 D9).
struct HostNames {
    hostname: String<32>,
    extra: Vec<String<64>, { config::EXTRA_HOST_NAMES_MAX }>,
}

impl HostNames {
    fn load() -> HostNames {
        let from_config = with_config(|c| {
            let system = c.system();
            let mut extra = Vec::new();
            for name in &system.extra_host_names {
                if let Ok(name) = String::try_from(name.as_str()) {
                    // Cannot fail: the stored list holds at most as many.
                    let _ = extra.push(name);
                }
            }
            HostNames {
                hostname: String::try_from(system.hostname.as_str()).unwrap_or_default(),
                extra,
            }
        });
        from_config.unwrap_or_else(|| HostNames {
            // Not reachable (`main` installs the manager first): the D4 fail-safe name.
            hostname: String::try_from(
                config::SystemConfig::fail_safe(storage::device_id())
                    .hostname
                    .as_str(),
            )
            .unwrap_or_default(),
            extra: Vec::new(),
        })
    }
}

static NAMES: StaticCell<HostNames> = StaticCell::new();
static EXTRA_NAMES: StaticCell<Vec<&'static str, { config::EXTRA_HOST_NAMES_MAX }>> =
    StaticCell::new();

/// What an `info` document borrows from: the controller's strings (copied out of the critical section
/// that core 1 publishes them under), the stored station SSID and the languages kept, whose versions stay
/// in the list `'l`. One per document being built.
#[derive(Default)]
pub struct InfoScratch<'l> {
    controller: Option<(ControllerStrings, ControllerHealth)>,
    station_ssid: String<32>,
    languages: Option<Vec<LanguageDoc<'l>, PACKS_KEPT_MAX>>,
}

/// The stored network's name (empty when none or when the configuration is not readable).
fn stored_station_ssid() -> String<32> {
    with_config(|c| String::try_from(c.system().wifi_ssid.as_str()).unwrap_or_default())
        .unwrap_or_default()
}

/// What every connection task shares, built once at boot.
pub struct Shared {
    hostname: &'static str,
    extra_host_names: &'static [&'static str],
    mac: [u8; 6],
    sta: Stack<'static>,
    /// The event stream's sessions (task 5.8, `events.rs`): core 0 only, which is why `Shared` is
    /// not `Sync` and is only ever reached from tasks of the core-0 executor.
    hub: &'static Hub,
    /// The firmware update's mailbox to the `config` task (`ota.rs`), core 0 only as the hub.
    ota: &'static ota::Mailbox,
    /// The language packs, core 0 only too.
    packs: &'static pack_path::Place,
}

impl Shared {
    pub fn hub(&self) -> &'static Hub {
        self.hub
    }

    /// The languages kept, for [`Shared::info`]. Not to be held across an `.await`.
    pub fn languages(&self) -> pack_path::Listed<'static> {
        self.packs.list()
    }

    /// The host name in force: a stored one applies at the next restart.
    pub fn hostname(&self) -> &'static str {
        self.hostname
    }

    /// `GET /api/v1/info` and the stream's `info` message (`m1-web-ui` A5, A6). `scratch` is the
    /// caller's scratch for what the document borrows (the controller's version strings, the stored
    /// station SSID and the languages); the document borrows from it, and from `listed`, the list of
    /// [`Shared::languages`].
    pub fn info<'i, 'l: 'i>(
        &'static self,
        listed: &'l pack_path::Listed<'_>,
        scratch: &'i mut InfoScratch<'l>,
    ) -> InfoDoc<'i> {
        let (version, build) = split_version(crate::NOVA_VERSION);
        let InfoScratch {
            controller,
            station_ssid,
            languages,
        } = scratch;
        *controller = controller_info::read();
        *station_ssid = stored_station_ssid();
        *languages = self.packs.each(listed, |_, pack| LanguageDoc {
            code: pack.code.code(),
            version: pack.version(),
        });
        // Each under its own lock, one after the other, never nested (design D3). The open pages
        // are those in force, empty while that state is not there, never the stored record. A
        // change of them or of the phases reaches every stream client with its next `info`
        // comparison, at most `ws::INFO_MIN_INTERVAL_MS` later (`m3-settings-by-subject` D6).
        let settings = SettingsView {
            hostname: self.hostname,
            open_pages: auth::with_auth(|a| a.open_pages()).unwrap_or(Pages::NONE),
            phases: read_config(|c| c.chosen_phases()).flatten(),
        };
        info_doc(
            version,
            build,
            self.mac,
            settings,
            crate::flash::erases(),
            controller.as_ref().map(|(c, health)| ControllerVersion {
                firmware: c.firmware.as_str(),
                rapi: c.rapi.as_str(),
                health: *health,
            }),
            self.network(station_ssid.as_str()),
        )
        .with_languages(languages.as_deref())
    }

    /// What the `wifi` task publishes: the station while it is up, has an address and a signal
    /// reading; the access point while it is up. The generated SSID of the access point is the
    /// hostname (`wifi::Credentials`); no password is reachable from here. `station_ssid` is the
    /// stored network's name read when the document is built: a join changes it without a restart
    /// (the station is on the stored network only, I8), so a copy taken at boot would name the
    /// network before the join, or none.
    fn network<'i>(&'static self, station_ssid: &'i str) -> NetworkView<'i> {
        let station = wifi::station_rssi_dbm()
            .zip(station_address(self.sta))
            .filter(|_| !station_ssid.is_empty())
            .map(|(rssi_dbm, address)| StationLink {
                ssid: station_ssid,
                ipv4: address.octets(),
                rssi_dbm,
            });
        let access_point = wifi::ap_running().then(|| AccessPointLink {
            ssid: self.hostname,
            clients: wifi::ap_clients(),
        });
        NetworkView {
            station,
            access_point,
            join: crate::join::status(),
        }
    }
}

static SHARED: StaticCell<Shared> = StaticCell::new();

/// One flag per connection task (`http_socket::Conn`): the station's first, then the access point's.
static CONNS: [Conn; STA_HTTP_TASKS + AP_HTTP_TASKS] =
    [const { Conn::new() }; STA_HTTP_TASKS + AP_HTTP_TASKS];

// Event-stream clients never hold every connection of the access point (task 5.8 safety review).
const _: () = assert!(
    ws::MAX_AP_CLIENTS < AP_HTTP_TASKS,
    "one access point connection stays free for commands"
);

// The long-lived clients never take more than the station's connections minus the 3 that commands
// and the UI's own requests need (`m1-web-ui` D19, spec `http-server` "Commands always find a
// connection").
const _: () = assert!(
    ws::MAX_CLIENTS + 3 <= STA_HTTP_TASKS,
    "at least 3 station connections stay free beside the long-lived clients"
);

/// The router state of one connection task: the shared part and the task's own `Conn`, which is how
/// a handler asks for the connection to be closed after its answer.
#[derive(Clone, Copy)]
pub struct Api {
    shared: &'static Shared,
    conn: &'static Conn,
}

pub type App = Router<ServicePathRouter<Api>>;

/// Build the shared state once, before the tasks start. Call after the configuration is installed.
/// Never inlined: the hub is built on the stack, see `config_task::load`.
#[inline(never)]
pub fn init(
    sta: Stack<'static>,
    ota: &'static ota::Mailbox,
    packs: &'static pack_path::Place,
) -> &'static Shared {
    // The revision observers of the installer resources, boxed on the heap (design D17, D19).
    revision::init();
    let names: &'static HostNames = NAMES.init(HostNames::load());
    let extra: &'static Vec<&'static str, { config::EXTRA_HOST_NAMES_MAX }> =
        EXTRA_NAMES.init(names.extra.iter().map(String::as_str).collect());
    // The console's boot identifier (`m1-debug-console` D3): here, after the radio, before any
    // HTTP task can serve a console message.
    crate::console_path::draw_boot_id();
    SHARED.init(Shared {
        hostname: names.hostname.as_str(),
        extra_host_names: extra.as_slice(),
        mac: storage::base_mac(),
        sta,
        hub: events::init(),
        ota,
        packs,
    })
}

/// Free heap that an HTTP buffer must leave (task 5.12, design D14): the radio, the network stacks
/// and the control turn allocate from the same heap, so HTTP clients cannot take it below this.
pub(crate) const HEAP_FLOOR_BYTES: usize = 32 * 1024;

/// `n` zeroed bytes from the heap, or `None` when it cannot be had or would leave less than
/// `HEAP_FLOOR_BYTES` free (never a panic: the allocation error handler would reset the unit, and
/// with it the RAPI link). The floor is checked and the buffer taken with no `.await` between, so
/// the other core-0 tasks cannot slip in; allocations of the radio or of core 1 can, so the floor is
/// approximate by their size.
pub(crate) fn try_buffer(n: usize) -> Option<HeapVec<u8>> {
    #[cfg(feature = "test-hooks")]
    if crate::hooks::refuses(n) {
        return None;
    }
    if crate::heap::free().saturating_sub(n) < HEAP_FLOOR_BYTES {
        return None;
    }
    let mut buffer = HeapVec::new();
    buffer.try_reserve_exact(n).ok()?;
    buffer.resize(n, 0);
    Some(buffer)
}

/// `make(args)` in a heap block of its own, or `args` back when the block cannot be had or would
/// leave less than `HEAP_FLOOR_BYTES` free. `Box::new` would end in the allocation error handler,
/// which resets the unit (task 5.8 safety review); `make` runs only once the block is there, so a
/// refusal gives the arguments back for an answer.
pub(crate) fn try_box_with<T, F>(args: T, make: impl FnOnce(T) -> F) -> Result<Box<F>, T> {
    let layout = Layout::new::<F>();
    if layout.size() == 0 {
        return Ok(Box::new(make(args)));
    }
    #[cfg(feature = "test-hooks")]
    if crate::hooks::refuses(layout.size()) {
        return Err(args);
    }
    if crate::heap::free().saturating_sub(layout.size()) < HEAP_FLOOR_BYTES {
        return Err(args);
    }
    // SAFETY: `layout` is not zero-sized, as `alloc` requires.
    let block = unsafe { alloc(layout) }.cast::<F>();
    if block.is_null() {
        return Err(args);
    }
    let value = make(args);
    // SAFETY: `block` is a live block of the global allocator with `F`'s layout: valid for one
    // write of `F`, and the memory `Box::from_raw` owns and frees with that same layout.
    unsafe {
        block.write(value);
        Ok(Box::from_raw(block))
    }
}

/// One connection at a time, for ever. What `picoserve::Server::listen_and_serve` does, except that
/// the request buffer is taken from the heap once a connection is accepted and given back when it
/// ends: only the socket buffers are part of this future (listening needs them), so an idle station
/// task costs 2.5 KB of DRAM instead of 6 KB, which is what lets the tasks fit beside the 32 KB main
/// stack of the classic ESP32 (design D14, task 5.1). A failed allocation drops that connection and
/// nothing else.
///
/// On the access point (`access_point`) it returns once that is off, only while no client is
/// connected (`m6-ap-memory` D2): a request in progress ends by itself or by its limits, so no
/// handler, held token or upload is ever dropped. On the station it never returns.
async fn serve(slot: usize, stack: Stack<'static>, shared: &'static Shared, access_point: bool) {
    let conn = &CONNS[slot];
    let app: App = Router::from_service(Api { shared, conn });
    let mut rx = [0u8; TCP_RX];
    let mut tx = [0u8; TCP_TX];
    while !access_point || wifi::ap_running() {
        let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
        // A TCP socket listens from the `accept` call below: the image-validity gate (task 6.3).
        crate::validity::HTTP_LISTENING.store(true, core::sync::atomic::Ordering::Release);
        let stopped = async {
            if access_point {
                ap_service::stopped().await
            } else {
                core::future::pending().await
            }
        };
        // The accept first: a client that is there is served, whatever the radio did since.
        match select(socket.accept(PORT), stopped).await {
            select::Either::First(Ok(())) => {}
            select::Either::First(Err(e)) => {
                warn!("http {}: accept failed: {:?}", slot, e);
                continue;
            }
            select::Either::Second(()) => return,
        }
        conn.reopen();
        // The same socket limits as `listen_and_serve`.
        socket.set_keep_alive(Some(Duration::from_secs(30)));
        socket.set_timeout(Some(Duration::from_secs(45)));
        let Some(mut http) = try_buffer(HTTP_BUFFER) else {
            warn!(
                "http {}: no memory for a request buffer, connection dropped",
                slot
            );
            socket.abort();
            continue;
        };
        // Errors are the peer's (timeouts, resets, malformed requests): nothing to do but go on.
        let _ = picoserve::Server::new(&app, &CONFIG, &mut http)
            .serve(GuardedSocket::new(socket, conn))
            .await;
    }
}

#[embassy_executor::task(pool_size = STA_HTTP_TASKS)]
pub async fn sta_task(id: usize, stack: Stack<'static>, shared: &'static Shared) -> ! {
    serve(id, stack, shared, false).await;
    // Not reached: the station's connections never end.
    core::future::pending().await
}

#[embassy_executor::task(pool_size = AP_HTTP_TASKS)]
pub async fn ap_task(id: usize, stack: Stack<'static>, shared: &'static Shared) -> ! {
    ap_service::run(Service::Http, || {
        serve(STA_HTTP_TASKS + id, stack, shared, true)
    })
    .await
}

/// A header that may appear once. `repeated` makes it unusable (module doc).
#[derive(Clone, Copy, Default)]
struct Header<'a> {
    value: Option<&'a [u8]>,
    repeated: bool,
}

impl<'a> Header<'a> {
    fn see(&mut self, value: &'a [u8]) {
        self.repeated |= self.value.is_some();
        self.value.get_or_insert(value);
    }

    /// The value, or `when_repeated` if the header came more than once.
    fn get(&self, when_repeated: Option<&'a [u8]>) -> Option<&'a [u8]> {
        if self.repeated {
            when_repeated
        } else {
            self.value
        }
    }
}

#[derive(Default)]
struct Wanted<'a> {
    host: Header<'a>,
    origin: Header<'a>,
    content_type: Header<'a>,
    authorization: Header<'a>,
    /// `Nova-Installer-Pin`, the firmware upload's step-up PIN (`m1-ota` D2).
    installer_pin: Header<'a>,
    content_length: Header<'a>,
    transfer_encoding: bool,
}

impl<'a> Wanted<'a> {
    fn of(headers: picoserve::request::Headers<'a>) -> Wanted<'a> {
        let mut wanted = Wanted::default();
        for (name, value) in headers {
            let value = value.as_raw();
            if name == "host" {
                wanted.host.see(value);
            } else if name == "origin" {
                wanted.origin.see(value);
            } else if name == "content-type" {
                wanted.content_type.see(value);
            } else if name == "authorization" {
                wanted.authorization.see(value);
            } else if name == "nova-installer-pin" {
                wanted.installer_pin.see(value);
            } else if name == "content-length" {
                wanted.content_length.see(value);
            } else if name == "transfer-encoding" {
                wanted.transfer_encoding = true;
            }
        }
        wanted
    }

    /// A request whose body length cannot be trusted: picoserve ignores `Transfer-Encoding` and
    /// reads the first of several, a malformed or a too large (does not fit a `usize`: it takes
    /// 0) `Content-Length` as it can, so the bytes after the head could be read as the next
    /// request. Answered 400 and the connection closed.
    fn framing_is_bad(&self) -> bool {
        let length_is_usable = self.content_length.value.is_none_or(|v| {
            // Digits only (no sign, no space), and a value `usize::from_str` takes, as picoserve's.
            v.iter().all(u8::is_ascii_digit)
                && core::str::from_utf8(v).is_ok_and(|s| s.parse::<usize>().is_ok())
        });
        self.transfer_encoding || self.content_length.repeated || !length_is_usable
    }
}

/// Stands for "no usable value": the guards refuse an empty Content-Type (415) and an empty bearer
/// token (401), and the literal `null` Origin (403).
const UNUSABLE: &[u8] = b"";
const NULL_ORIGIN: &[u8] = b"null";

/// What `api` sees as a body above the limit: any `MAX_BODY + 1` bytes (the guard only looks at the
/// length, and the content is never parsed because the 413 comes first), kept in flash so no task
/// pays RAM for it.
static OVERSIZE: [u8; MAX_BODY + 1] = [0; MAX_BODY + 1];

/// The body, from the picoserve buffer: after the headers, which leave it at least `MAX_BODY` bytes
/// unless they are over 1 KB. A body over the limit is not read (picoserve drains it under its read
/// timeout before it answers) and shows as `OVERSIZE`; so does one that does not fit the buffer
/// with its headers (413 either way: this server will not take that request).
async fn read_body<'b, R: Read>(
    connection: &'b mut RequestBodyConnection<'_, R>,
) -> Result<&'b [u8], ApiError> {
    if connection.content_length() > MAX_BODY {
        return Ok(&OVERSIZE);
    }
    match connection.body().read_all().await {
        Ok(body) => Ok(body),
        Err(ReadAllBodyError::BufferIsTooSmall { .. }) => Ok(&OVERSIZE),
        // The peer went away or sent less than it announced.
        Err(_) => Err(ApiError::InvalidBody),
    }
}

/// A broker certificate, read into `room`, which is as long as it may be.
async fn read_certificate<'b, R: Read>(
    connection: &mut RequestBodyConnection<'_, R>,
    room: &'b mut [u8],
) -> Result<&'b [u8], ApiError> {
    let body = room
        .get_mut(..connection.content_length())
        .ok_or(ApiError::BodyTooLarge)?;
    let read = connection.body().reader().read_exact(body).await;
    // As in `read_body`: a part of a certificate goes no further.
    read.map_err(|_| ApiError::InvalidBody)?;
    Ok(body)
}

// What is left of the reply buffer holds the answer of the route, or any error.
const _: () = assert!(STATE_BUF - MAX_CERTIFICATE_BODY >= ERROR_BUF);

/// A request with its connection: the head, the body not read yet, the writer.
type Args<'f, R, W> = (Api, RequestParts<'f>, RequestBodyConnection<'f, R>, W);

impl PathRouterService for Api {
    // Not an `async fn`, which would keep the arguments once more in each connection task.
    fn call_path_router_service<R: Read, W: ResponseWriter<Error = R::Error>>(
        &self,
        _state: &(),
        _path_parameters: (),
        _path: Path<'_>,
        request: Request<'_, R>,
        response_writer: W,
    ) -> impl Future<Output = Result<ResponseSent, W::Error>> {
        let Request {
            parts,
            body_connection,
        } = request;
        // 1. Firmware update and languages (module doc), before any buffer of `serve_here` is taken.
        match apart((*self, parts, body_connection, response_writer)) {
            Ok(route) => Either::First(route),
            Err((api, parts, body, writer)) => {
                Either::Second(OwnFrame(api.serve_here(parts, body, writer)))
            }
        }
    }
}

/// The routes with a future of their own.
fn is_apart(path: &[u8]) -> bool {
    path == api::firmware_update::PATH
        || path == api::firmware_update::DOWNLOAD_PATH
        || is_language(path)
}

/// The heap future of such a route, or the request back: another path, or no memory.
fn apart<'f, R: Read, W: ResponseWriter<Error = R::Error>>(
    args: Args<'f, R, W>,
) -> Result<impl Future<Output = Result<ResponseSent, W::Error>>, Args<'f, R, W>> {
    let path = args.1.path().encoded().as_bytes();
    if !is_apart(path) {
        Err(args)
    } else if path == api::firmware_update::PATH {
        Ok(Either::First(boxed(args, upload::serve)?))
    } else if path == api::firmware_update::DOWNLOAD_PATH {
        Ok(Either::Second(Either::First(boxed(args, download::serve)?)))
    } else {
        Ok(Either::Second(Either::Second(boxed(
            args,
            languages::serve,
        )?)))
    }
}

/// Never inlined: what it builds on the stack is gone before the future is polled.
#[inline(never)]
fn boxed<T, F: Future>(args: T, make: impl FnOnce(T) -> F) -> Result<OwnFrame<Pin<Box<F>>>, T> {
    Ok(OwnFrame(Box::into_pin(try_box_with(args, make)?)))
}

/// `F`, polled in a stack frame of its own. The routes of [`apart`] are then beside
/// [`Api::serve_here`] and not under it: the handshake of a download needs the 5 KB of that frame.
struct OwnFrame<F>(F);

impl<F: Future> Future for OwnFrame<F> {
    type Output = F::Output;

    #[inline(never)]
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        // SAFETY: the field is pinned with its owner: it is never moved out, and there is no `Drop`.
        unsafe { self.map_unchecked_mut(|own| &mut own.0) }.poll(cx)
    }
}

impl Api {
    /// Every route that [`apart`] gives back: 503 `busy` for its own ones, after the guard.
    async fn serve_here<R: Read, W: ResponseWriter<Error = R::Error>>(
        self,
        parts: RequestParts<'_>,
        mut body_connection: RequestBodyConnection<'_, R>,
        mut response_writer: W,
    ) -> Result<ResponseSent, W::Error> {
        // The arrival of the request, before its body is read, on the clock of core 1: an installer
        // command has its time to leave from here (`controller_path`).
        let arrived_ms = Instant::now().as_millis();
        // Before the body too: a report is refused if settings that it depends on are stored meanwhile.
        let admitted = MQTT_READINGS.revisions();
        // 2. Captive answer of the access point (task 3.2, design D3): a foreign Host on a GET or HEAD
        // outside `/api/` and `/debug/` gets a body-free 302 instead of the guard's 403. Asked before
        // any buffer is taken (the answer is static bytes) and before the guard; the station's tasks
        // always get `None` (I1, I6). The connection closes after it, so nothing after the head of
        // a request that did not frame its body is read as the next request.
        let wanted = Wanted::of(parts.headers());
        if let Some(answer) = self.captive(
            parts.method().as_bytes(),
            wanted.host.get(None),
            parts.path().encoded().as_bytes(),
        ) {
            #[cfg(feature = "test-hooks")]
            crate::hooks::note_captive_http_answer();
            let connection = body_connection.finalize().await?;
            self.conn.close_after_response();
            return assets::write_captive(answer, connection, response_writer).await;
        }
        // 3. Reply buffer, taken from the heap per request; without memory the small one still
        // holds every error envelope (`Busy` for a state document that does not fit). An event-stream
        // upgrade is answered 101 or by an error envelope: it takes none, so its heap peak
        // (`events::UPGRADE_PEAK_BYTES`) counts the state document once, in the session's buffer.
        let websocket_upgrade = is_websocket_handshake(&parts);
        let event_stream = websocket_upgrade && parts.path().encoded().as_bytes() == EVENTS_PATH;
        let mut small = [0u8; ERROR_BUF];
        let mut big = if event_stream {
            None
        } else {
            try_buffer(STATE_BUF)
        };
        let buf: &mut [u8] = match big.as_mut() {
            Some(big) => big.as_mut_slice(),
            None => &mut small,
        };

        // Test images answer `/debug/...` with their hook routes (`hooks.rs`), a raw body
        // included; every other answer is JSON.
        #[cfg(feature = "test-hooks")]
        let mut content_type = "application/json";
        #[cfg(not(feature = "test-hooks"))]
        let content_type = "application/json";

        // 4. Framing and body.
        let host = wanted.host.get(None);
        let origin = wanted.origin.get(Some(NULL_ORIGIN));
        let path = parts.path().encoded().as_bytes();
        let long = body_limit(parts.method().as_bytes(), path) > MAX_BODY;
        // No room without the large buffer: 503 `busy` below.
        let (room, buf) = if long && buf.len() > MAX_CERTIFICATE_BODY {
            buf.split_at_mut(MAX_CERTIFICATE_BODY)
        } else {
            (&mut [][..], buf)
        };
        let body = if is_apart(path) || (long && room.is_empty()) {
            Err(ApiError::Busy)
        } else if wanted.framing_is_bad() {
            Err(ApiError::InvalidBody)
        } else if long {
            read_certificate(&mut body_connection, room).await
        } else {
            read_body(&mut body_connection).await
        };
        // A body that cannot be read, cannot be trusted or is over the limit (unread, so the bytes
        // after it are not the next request) ends the connection after its answer.
        // So does any answer on the path of a report.
        let path = parts.path().encoded().as_bytes();
        let close = path.starts_with(api::input_report::PATHS)
            || body.as_ref().map_or(true, |b| core::ptr::eq(*b, &OVERSIZE));
        // A restart or reset token, dropped once the answer is written (module doc); every early
        // return below drops it too, which is what the design asks for a failed write.
        let mut held = Held::none();
        // 5. UI asset: a path that names one (task 5.9) is answered by `assets` after the same
        // Host and Origin check; its errors are the API's envelopes, with the UI's CSP header.
        let ui = assets::find(parts.path().encoded().as_bytes());
        // An admitted event-stream client (task 5.8), upgraded instead of answered.
        let mut events_session = None;
        let outcome: Result<assets::Served, Reply> = match (body, ui) {
            (Ok(_), Some(asset)) => {
                let if_none_match = parts.headers().get("If-None-Match").map(|v| v.as_raw());
                self.answer_ui(
                    asset,
                    parts.method().as_bytes(),
                    host,
                    origin,
                    if_none_match,
                )
                .map_err(|e| error_reply(e, buf))
            }
            // Test images: the one hook route that waits, in a box of its own like the upload
            // (`m6-tls-client` D11), but under this frame: more stack than an update takes. Apart
            // from the other routes: nothing built for them is then held across its wait, which
            // would grow every connection task.
            #[cfg(feature = "test-hooks")]
            (Ok(body), None) if parts.path().encoded().as_bytes() == crate::hooks::TLS_PATH => {
                let served = match self.debug_tls(
                    host,
                    origin,
                    parts.method().as_bytes(),
                    wanted.authorization.get(Some(UNUSABLE)),
                    body,
                    buf,
                ) {
                    Ok(route) => Box::into_pin(route).await,
                    Err(e) => Err(e),
                };
                Err(served.map_or_else(|e| error_reply(e, buf), |served| served.reply))
            }
            (Ok(body), None) => {
                // 6. Routing.
                let request = ApiRequest {
                    method: parts.method().as_bytes(),
                    path: parts.path().encoded().as_bytes(),
                    host,
                    origin,
                    content_type: wanted.content_type.get(Some(UNUSABLE)),
                    authorization: wanted.authorization.get(Some(UNUSABLE)),
                    query: &[],
                    websocket_upgrade,
                    body,
                };
                let routed = self.with_policy(|policy| dispatch(policy, &request));
                // 7. Event stream (task 5.8, design D6): an upgrade that passes the guard and the
                // router takes a hub slot before its 101, or is refused 503 like any answer.
                if matches!(routed, Ok(Call::Events)) {
                    match events::admit(self.shared, self.interface()) {
                        // Upgraded below, once `request` is out of scope (a value in scope at two
                        // awaits is kept apart in the connection task's static future); the 503
                        // placeholder is never written.
                        Ok(session) => {
                            events_session = Some(session);
                            Err(EMPTY_503)
                        }
                        Err(e) => Err(error_reply(e, buf)),
                    }
                } else {
                    // 8. Handler.
                    #[cfg(feature = "test-hooks")]
                    let debug_answer = self.debug_answer(
                        &request,
                        parts.query().map_or("", |q| q.0),
                        buf,
                        &mut content_type,
                    );
                    #[cfg(not(feature = "test-hooks"))]
                    let debug_answer = None;
                    let answered = match debug_answer {
                        Some(answered) => answered,
                        None => {
                            self.answer(routed, request.authorization, arrived_ms, admitted, buf)
                                .await
                        }
                    };
                    match answered {
                        Ok((reply, token)) => {
                            held = token;
                            Err(reply)
                        }
                        Err(e) => Err(error_reply(e, buf)),
                    }
                }
            }
            // The guard still comes first (design D4): a foreign Host is 403, not 400.
            (Err(e), _) => Err(self.refuse(host, origin, e, buf)),
        };

        // 9. Upgrade of an admitted event stream.
        let outcome = match events_session {
            None => outcome,
            Some(session) => {
                let upgrade = events::Upgrade {
                    session,
                    parts,
                    body: body_connection,
                    response_writer,
                };
                match events::upgrade(upgrade) {
                    Ok(stream) => return stream.await,
                    // No memory for the session's state: 503 `busy`, and dropping the session
                    // frees its slot.
                    Err(back) => {
                        events::Upgrade {
                            body: body_connection,
                            response_writer,
                            ..
                        } = back;
                        Err(error_reply(ApiError::Busy, buf))
                    }
                }
            }
        };
        // 10. The rest of the body: drains what is left of an over-long one (bounded by the read
        // timeout) and cancels the read timer before the write starts.
        let connection = body_connection.finalize().await?;
        if close {
            self.conn.close_after_response();
        }
        // 11. The answer: one `Response` type for the 200 of an asset and for every JSON answer
        // (`assets` module doc).
        let (status, payload, content_type, headers) = match outcome {
            Ok(assets::Served::Full(asset)) => (
                StatusCode::OK,
                Payload::Bytes(asset.gzip),
                asset.content_type,
                assets::Headers::Asset(asset),
            ),
            Ok(assets::Served::NotModified(asset)) => {
                return assets::write_not_modified(asset, connection, response_writer).await;
            }
            Err(reply) => (
                StatusCode::new(reply.status),
                reply_payload(&reply, buf, content_type),
                content_type,
                assets::Headers::Api {
                    retry_after_s: reply.retry_after_s,
                    ui: ui.is_some(),
                    close,
                },
            ),
        };
        let sent = Response::new(status, payload)
            .with_content_type(content_type)
            .with_headers(headers)
            .write_to(connection, response_writer)
            .await;
        // 12. The token: the answer is written and flushed, or abandoned; either way it acts now
        // (design D12). Unlike the upload route, a token answer never closes the connection (`close`
        // is set only for a report, and for a body refused before any handler runs), so an error here
        // is a real failed write.
        if sent.is_err() && held.is_token() {
            warn!("http: a reset or restart answer could not be written, acting on it anyway");
        }
        drop(held);
        sent
    }

    /// The network this connection task serves: the access point's tasks follow the station's in
    /// `CONNS`.
    fn interface(&self) -> Interface {
        let on_ap = CONNS
            .get(STA_HTTP_TASKS..)
            .is_some_and(|ap| ap.iter().any(|c| core::ptr::eq(c, self.conn)));
        if on_ap {
            Interface::AccessPoint
        } else {
            Interface::Station
        }
    }

    /// Run `f` with the guard's view of the device's names: the hostname and extra host names, and
    /// the address of the interface this connection came through, never the other's (task 3.2, I19,
    /// design D3): 192.168.4.1 on the access point, the station's own address on the station (none
    /// while it has none). With the access point kept beside a joined station, a LAN host at
    /// 192.168.4.1 is therefore no valid Host or Origin on the station side.
    // Out of line for the image size only (change `shared-locks`).
    #[inline(never)]
    fn with_policy<T>(&self, f: impl FnOnce(&HostPolicy) -> T) -> T {
        let shared = self.shared;
        let mut slot = [Ipv4Addr::UNSPECIFIED; 1];
        f(&HostPolicy::for_interface(
            self.interface(),
            shared.hostname,
            station_address(shared.sta),
            shared.extra_host_names,
            &mut slot,
        ))
    }

    /// The captive answer for a request through this connection, if the access point owes one
    /// (`api::captive::classify`, which answers `None` for the station).
    fn captive(&self, method: &[u8], host: Option<&[u8]>, path: &[u8]) -> Option<CaptiveAnswer> {
        self.with_policy(|policy| captive::classify(self.interface(), policy, method, host, path))
    }

    /// The handler of each call, or the refusal of the router. A call without an arm does not compile.
    async fn answer(
        &self,
        routed: Result<Call<'_>, ApiError>,
        authorization: Option<&[u8]>,
        arrived_ms: u64,
        admitted: Revisions,
        buf: &mut [u8],
    ) -> Result<(Reply, Held), ApiError> {
        let reply = match routed? {
            Call::GetState => state(buf),
            Call::GetInfo => self.info(buf),
            Call::GetHistory => history(buf),
            Call::GetSchedule => schedule_path::get(buf),
            Call::PutSchedule(gated) => schedule_path::put(gated, authorization, buf),
            Call::InputReport(report) => report_path::accept(report, authorization, admitted, buf),
            // Waits for core 1 (≤ `REPLY_TIMEOUT_MS`), rendered from its `Outcome` only (design D5).
            Call::Command(command) => {
                let outcome = command_path::submit(command).await;
                render_outcome(outcome, buf).map_err(|_| ApiError::Busy)
            }
            Call::Login(gated) => auth::login(gated, buf).await,
            Call::Logout(gated) => auth::logout(gated, authorization, buf),
            Call::SetPin(gated) => auth::set_pin(gated, authorization, buf).await,
            Call::SetAccess(gated) => auth::set_access(gated, authorization, buf).await,
            Call::ChangeInputToken(gated) => token_path::change(gated, authorization, buf).await,
            Call::Installer(call, access) => {
                installer_path::answer(call, access, authorization, arrived_ms, buf).await
            }
            // The interface: a join through the station gets a grace of 1 s (`m1-setup-network` 3.3).
            Call::WifiJoin(gated) => {
                join::handle(gated, authorization, self.interface(), buf).await
            }
            Call::PutConsole(gated) => console_path::toggle(gated, authorization, buf),
            Call::ConsoleRapi(gated) => console_path::send_rapi(gated, authorization, buf).await,
            // These two act once their 202 is written: it comes with a token (module doc).
            Call::Restart(gated) => return reset_path::restart(gated, authorization, buf),
            Call::FactoryReset(gated) => {
                return reset_path::factory_reset(gated, authorization, buf).await;
            }
            // Unreachable: `serve_here` takes `Ok(Call::Events)` before it calls `answer`.
            Call::Events => Err(ApiError::NotFound),
        };
        reply.map(|reply| (reply, Held::none()))
    }

    /// A request for an embedded UI asset: the Host and Origin check of every route (403
    /// `origin_rejected` for a rebinding host), then GET only, then the cache validator.
    // Out of line for the image size only (change `shared-locks`), as `with_policy`.
    #[inline(never)]
    fn answer_ui(
        &self,
        asset: &'static api::ui::Asset,
        method: &[u8],
        host: Option<&[u8]>,
        origin: Option<&[u8]>,
        if_none_match: Option<&[u8]>,
    ) -> Result<assets::Served, ApiError> {
        self.with_policy(|policy| check_host_origin(policy, host, origin))?;
        if method != b"GET" {
            return Err(ApiError::MethodNotAllowed);
        }
        Ok(assets::serve(asset, if_none_match))
    }

    /// The error for a request that has no usable body: the Host and Origin guard first, then `e`.
    fn refuse(
        &self,
        host: Option<&[u8]>,
        origin: Option<&[u8]>,
        e: ApiError,
        buf: &mut [u8],
    ) -> Reply {
        let e = self
            .with_policy(|policy| check_host_origin(policy, host, origin))
            .err()
            .unwrap_or(e);
        error_reply(e, buf)
    }

    fn info(&self, buf: &mut [u8]) -> Result<Reply, ApiError> {
        let listed = self.shared.languages();
        let mut scratch = InfoScratch::default();
        render::json(200, &self.shared.info(&listed, &mut scratch), buf).map_err(|_| ApiError::Busy)
    }
}

/// The rows are copied under the lock and rendered outside it (`m4-session-history` D6). Not
/// inlined: the copy is on the stack for this call only, never in a task's state.
#[inline(never)]
fn history(buf: &mut [u8]) -> Result<Reply, ApiError> {
    let rows = read_config(|c| Vec::<ClosedSession, HISTORY_ROWS>::from_slice(c.history()))
        .and_then(Result::ok)
        .ok_or(ApiError::Busy)?;
    api::history::render(&rows, buf).map_err(|_| ApiError::Busy)
}

fn state(buf: &mut [u8]) -> Result<Reply, ApiError> {
    let published = published_state().ok_or(ApiError::Busy)?;
    let ctx = state_context(&published)?;
    let snapshot = published.snapshot;
    let now_ms = Instant::now().as_millis();
    #[cfg(feature = "test-hooks")]
    crate::hooks::note_snapshot_age(now_ms, snapshot.read_at_ms);
    render::json(200, &state_doc(&snapshot, now_ms, &ctx), buf).map_err(|_| ApiError::Busy)
}

/// The headers picoserve's `WebSocketUpgrade` checks, checked the same way before a hub slot is
/// taken, so the handshake it builds after the admission cannot be refused.
fn is_websocket_handshake(parts: &RequestParts<'_>) -> bool {
    let headers = parts.headers();
    parts.method().eq_ignore_ascii_case("get")
        && headers.get("upgrade").is_some_and(|v| v == "websocket")
        && headers
            .get("sec-websocket-version")
            .is_some_and(|v| v == "13")
        && headers.get("sec-websocket-key").is_some()
}

/// What `state_doc` takes from the configuration layer and the clock, plus the views of the same
/// publish as the snapshot it renders (`shared::published_state`).
pub(crate) fn state_context(published: &Published) -> Result<StateContext, ApiError> {
    let &Published {
        snapshot: _,
        shedding: shedding_view,
        solar: solar_view,
        session_limit,
        schedule: schedule_view,
        vehicle,
        access,
    } = published;
    // One config critical section: the limits view is copied out under it, the applier's lock
    // nested inside in the one order (config -> applier, `installer_path`), and hashed after
    // both are released (design D17). The system record is not copied: its digest is kept by
    // `revision` (it holds the station password, which no render path touches).
    // `read_config`: this only reads, and the MQTT task calls it too.
    let (pin_status, commissioned, warnings, limits, shedding, solar, energy, schedule, remote) =
        read_config(|c| {
            (
                c.pin_status(),
                c.is_commissioned(),
                c.warnings(),
                APPLIER.lock(|a| a.borrow().view(c)),
                c.shedding(),
                c.solar(),
                // Nova's meter, copied out under the same lock (m2-phases-energy-meter D10).
                EnergyView::of(c.energy_meter()),
                *c.schedule(),
                c.rfid().remote_start(),
            )
        })
        .ok_or(ApiError::Busy)?;
    // No `.await` between the copy above and these observations: on the one core-0 executor no
    // other task observes in between, so the digests are seen in the order the documents were read.
    let limits_rev = revision::observe_limits(&limits);
    let system_rev = revision::observe_system();
    let shedding_rev = revision::observe_shedding(&shedding);
    let solar_rev = revision::observe_solar(&solar, shedding.refresh_delay_s);
    let schedule_rev = revision::observe_schedule(&schedule);
    // A pending first claim already counts as claimed (m1-api-v1 D12); taken after the config lock
    // is released, never inside it (design D3).
    let pin_status = auth::pin_status().unwrap_or(pin_status);
    Ok(StateContext {
        clock: sntp::clock_status().unwrap_or(ClockStatus::Unset),
        clock_jumped: sntp::clock_jumped(),
        storage_read_only: crate::storage::read_only(),
        pin_status,
        commissioned,
        warnings,
        firmware_update: ota::progress(),
        last_update_failed: ota::last_update_failed(),
        safety_check_disabled: controller_info::safety_check_disabled(),
        limits_rev,
        system_rev,
        shedding_rev,
        shedding: shedding_view,
        solar_rev,
        solar: solar_view,
        session_limit,
        schedule_enabled: schedule.enabled,
        schedule_rev,
        schedule: schedule_view,
        vehicle,
        rfid: RfidView {
            access,
            remote_start: remote,
            unknown_badge_at_ms: UNKNOWN_BADGE_AT.lock(core::cell::Cell::get),
        },
        energy,
    })
}

/// `NOVA_VERSION` is `<crate version>+<source revision>`; the contract's `firmware_version` and
/// `build` are the two halves (at most 32 and 48 characters).
pub(crate) fn split_version(full: &str) -> (&str, &str) {
    let (version, build) = full.split_once('+').unwrap_or((full, ""));
    (
        version.get(..32).unwrap_or(version),
        build.get(..48).unwrap_or(build),
    )
}

/// Unreachable with an `ERROR_BUF` buffer or larger; an empty 503 beats a panic on the network path.
const EMPTY_503: Reply = Reply {
    status: 503,
    len: 0,
    retry_after_s: None,
};

/// The body of a rendered reply; on test images, the generated body of `/debug/noise` (`hooks`
/// marks it by its content type, so no other state crosses the handler's awaits).
fn reply_payload<'b>(reply: &Reply, buf: &'b [u8], content_type: &str) -> Payload<'b> {
    #[cfg(feature = "test-hooks")]
    if content_type == crate::hooks::NOISE_CONTENT_TYPE {
        return Payload::Noise(reply.len);
    }
    #[cfg(not(feature = "test-hooks"))]
    let _ = content_type;
    Payload::Bytes(&buf[..reply.len])
}

/// The error envelope. `render::error` only fails for a buffer under `ERROR_BUF`, never here.
fn error_reply(e: ApiError, buf: &mut [u8]) -> Reply {
    render::error(e, buf).unwrap_or(EMPTY_503)
}

/// Test images (`test-hooks`, task 5.2): the answer of a `/debug/...` path, from the hook routes after
/// the same Host and Origin guard as every API route; `None` for every other path.
#[cfg(feature = "test-hooks")]
impl Api {
    fn debug_answer(
        &self,
        request: &ApiRequest<'_>,
        query: &str,
        buf: &mut [u8],
        content_type: &mut &'static str,
    ) -> Option<Result<(Reply, Held), ApiError>> {
        if !crate::hooks::is_hook_path(request.path) {
            return None;
        }
        let served = self
            .with_policy(|policy| check_host_origin(policy, request.host, request.origin))
            .and_then(|()| {
                crate::hooks::serve(
                    self.shared.hub.clients(),
                    request.method,
                    request.path,
                    query.as_bytes(),
                    request.authorization,
                    request.body,
                    buf,
                )
            });
        Some(served.map(|served| {
            *content_type = served.content_type;
            (served.reply, Held::none())
        }))
    }

    /// The route of `POST /debug/tls`, guarded and boxed, ready to be awaited.
    fn debug_tls<'b>(
        &self,
        host: Option<&[u8]>,
        origin: Option<&[u8]>,
        method: &'b [u8],
        authorization: Option<&'b [u8]>,
        body: &'b [u8],
        buf: &'b mut [u8],
    ) -> Result<Box<impl Future<Output = Result<crate::hooks::Served, ApiError>> + use<'b>>, ApiError>
    {
        self.with_policy(|policy| check_host_origin(policy, host, origin))?;
        let args = (self.shared.sta, method, authorization, body, buf);
        try_box_with(args, |(stack, method, authorization, body, buf)| {
            crate::hooks::tls(stack, method, authorization, body, buf)
        })
        .map_err(|_| ApiError::Busy)
    }
}
