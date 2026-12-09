//! picoserve: `GET /` (text), `GET /status` (key=value diagnostics), `GET /log?since=n` (RAM log ring), `GET /ws` (WebSocket echo), and the
//! OTA upload (`POST /update`) and confirm/rollback hooks. Two tasks per stack (STA and AP), one connection each.

use alloc::{format, string::String};
use core::convert::Infallible;
use core::net::Ipv4Addr;
use core::sync::atomic::Ordering;

use embassy_net::Stack;
use embassy_time::Duration;
use picoserve::{
    Router,
    extract::FromRequestParts,
    request::RequestParts,
    response::{
        StatusCode,
        chunked::{ChunkWriter, ChunkedResponse, Chunks, ChunksWritten},
        ws::{Message, ReadMessageError, SocketRx, SocketTx, WebSocketCallback, WebSocketUpgrade},
    },
    routing::{PathRouter, get, post},
};

#[cfg(feature = "tls")]
use crate::tls;
use crate::{heap, logger, net, ota, rapi_link, wifi};

const HTTP_PORT: u16 = 80;

struct EchoSocket;

impl WebSocketCallback for EchoSocket {
    async fn run<R: picoserve::io::Read, W: picoserve::io::Write<Error = R::Error>>(
        self,
        mut rx: SocketRx<R>,
        mut tx: SocketTx<W>,
    ) -> Result<(), W::Error> {
        let mut buffer = [0u8; 256];
        loop {
            // The signal never fires: the loop ends on Close or on a protocol error.
            match rx
                .next_message(&mut buffer, core::future::pending::<Infallible>())
                .await?
                .ignore_never_b()
            {
                Ok(Message::Text(data)) => tx.send_text(data).await?,
                Ok(Message::Binary(data)) => tx.send_binary(data).await?,
                Ok(Message::Close(reason)) => {
                    tx.close(reason).await?;
                    return Ok(());
                }
                Ok(Message::Ping(data)) => tx.send_pong(data).await?,
                Ok(Message::Pong(_)) => {}
                Err(error) => {
                    let code = ReadMessageError::code(&error);
                    tx.close((code, "websocket error")).await?;
                    return Ok(());
                }
            }
        }
    }
}

const CONTENT_TYPE_HTML: (&str, &str) = ("Content-Type", "text/html; charset=utf-8");
const INDEX_HTML: &str = "<!doctype html><title>nova fw-nostd</title><h1>OpenEVSE Nova spike (fw-nostd)</h1>\
<p><a href=/status>status</a> <a href=/log>log</a></p><h2>firmware upload</h2>\
<input type=file id=f><button onclick=up()>upload</button> <span id=m></span>\
<script>function up(){var x=document.getElementById('f').files[0];if(!x)return;\
m.textContent='uploading...';fetch('/update',{method:'POST',\
headers:{'Content-Type':'application/octet-stream'},body:x})\
.then(r=>r.text().then(t=>m.textContent=r.status+' '+t))\
.catch(e=>m.textContent='error '+e)}</script>";

/// `<crate version>+<git short hash>` (build.rs); just the crate version when git was unavailable.
pub const fn version() -> &'static str {
    match option_env!("NOVA_VERSION") {
        Some(v) => v,
        None => env!("CARGO_PKG_VERSION"),
    }
}

fn na<T: core::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(|| String::from("na"), |v| format!("{v}"))
}

/// `GET /status`: `key=value` lines, same keys as fw-std.
async fn status() -> String {
    let load = |a: &core::sync::atomic::AtomicU32| a.load(Ordering::Relaxed);
    let tls = tls_stats();
    let tls_result = match tls.result {
        None => String::from("pending"),
        Some(Ok(())) => String::from("ok"),
        Some(Err(e)) => format!("err:{e}"),
    };
    let ip = net::STA_IP.load(Ordering::Relaxed);
    let gv = rapi_link::last_gv();
    let (log_first, log_last) = logger::bounds();
    let free = heap::free();
    format!(
        "spike=fw-nostd\nversion={}\nuptime_ms={}\nfree_heap={free}\nmin_free_heap={}\n\
         tls_result={tls_result}\ntls_heap_before={}\ntls_heap_min={}\ntls_heap_after={}\n\
         sta_up={}\nsta_ip={}\nsta_reconnects={}\nap_fallback_up={}\nota_state={}\n\
         rapi_tx={}\nrapi_rx={}\nrapi_timeouts={}\nrapi_last_gv={}\n\
         rapi_core={}\nrapi_rtt_max_ms={}\nrapi_gap_max_ms={}\n\
         log_first_seq={log_first}\nlog_last_seq={log_last}\nota_msg={}\n",
        version(),
        embassy_time::Instant::now().as_millis(),
        heap::min_free(),
        na(tls.before),
        na(tls.min),
        na(tls.after),
        net::STA_UP.load(Ordering::Relaxed),
        if ip == 0 {
            String::from("na")
        } else {
            format!("{}", Ipv4Addr::from(ip))
        },
        load(&wifi::ASSOCIATIONS).saturating_sub(1),
        wifi::AP_ACTIVE.load(Ordering::Relaxed),
        ota::running_state(),
        load(&rapi_link::TX),
        load(&rapi_link::RX_LINES),
        load(&rapi_link::TIMEOUTS),
        if gv.is_empty() { "na" } else { gv.as_str() },
        match load(&rapi_link::CORE) {
            u32::MAX => String::from("na"),
            core => format!("{core}"),
        },
        load(&rapi_link::RTT_MAX_MS),
        load(&rapi_link::GAP_MAX_MS),
        ota::status_line(),
    )
}

#[cfg(feature = "tls")]
use tls::stats as tls_stats;

/// Without `tls` there is no probe: report it as never run (same `/status` keys).
#[cfg(not(feature = "tls"))]
mod no_tls {
    pub struct Stats {
        pub result: Option<Result<(), &'static str>>,
        pub before: Option<usize>,
        pub min: Option<usize>,
        pub after: Option<usize>,
    }
    pub fn stats() -> Stats {
        Stats {
            result: None,
            before: None,
            min: None,
            after: None,
        }
    }
}
#[cfg(not(feature = "tls"))]
use no_tls::stats as tls_stats;

/// `?since=<n>` of the request (0 when absent or unparsable).
struct Since(u32);

impl<'r, State> FromRequestParts<'r, State> for Since {
    type Rejection = (StatusCode, &'static str);

    async fn from_request_parts(
        _state: &'r State,
        parts: &RequestParts<'r>,
    ) -> Result<Self, Self::Rejection> {
        let n = parts
            .query()
            .and_then(|q| q.0.split('&').find_map(|kv| kv.strip_prefix("since=")))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        Ok(Since(n))
    }
}

/// Streams the ring one line per chunk; the ring lock is held for one line copy at a time, never across a write.
struct LogChunks {
    after: u32,
}

impl Chunks for LogChunks {
    fn content_type(&self) -> &'static str {
        "text/plain; charset=utf-8"
    }

    async fn write_chunks<W: picoserve::io::Write>(
        self,
        mut out: ChunkWriter<W>,
    ) -> Result<ChunksWritten, W::Error> {
        let mut cur = self.after;
        let mut line = [0u8; logger::MAX_LINE];
        while let Some((seq, n)) = logger::next_after(cur, &mut line) {
            if seq > cur.saturating_add(1) {
                out.write_fmt(format_args!(
                    "{} # gap: lines {}..{} lost\n",
                    seq - 1,
                    cur + 1,
                    seq - 1
                ))
                .await?;
            }
            let text = core::str::from_utf8(&line[..n]).unwrap_or("?");
            out.write_fmt(format_args!("{seq} {text}\n")).await?;
            cur = seq;
        }
        out.finalize().await
    }
}

/// X-Log-Last / X-Uptime-Ms let pull-log.sh notice a reboot (seq restarts at 1, uptime drops).
async fn log(Since(after): Since) -> impl picoserve::response::IntoResponse {
    ChunkedResponse::new(LogChunks { after })
        .into_response()
        .with_header("X-Log-Last", logger::bounds().1)
        .with_header("X-Uptime-Ms", embassy_time::Instant::now().as_millis())
}

fn app() -> Router<impl PathRouter> {
    Router::new()
        .route("/", get(|| async { (CONTENT_TYPE_HTML, INDEX_HTML) }))
        .route("/status", get(status))
        .route("/log", get(log))
        .route(
            "/ws",
            get(|upgrade: WebSocketUpgrade| async move { upgrade.on_upgrade(EchoSocket) }),
        )
        // Contract: raw `application/octet-stream` body = the .bin app image (not multipart).
        // Spike: no auth. Production OTA needs installer auth (M1).
        .route("/update", post(|_: ota::Uploaded| async { "rebooting\n" }))
        .route(
            "/ota/confirm",
            get(|| async { ota::request(ota::Command::Confirm) }),
        )
        .route(
            "/ota/rollback",
            get(|| async { ota::request(ota::Command::Rollback) }),
        )
}

#[embassy_executor::task(pool_size = 4)]
pub async fn web_task(id: usize, stack: Stack<'static>) -> ! {
    let app = app();
    let config = picoserve::Config::new(picoserve::Timeouts {
        start_read_request: Duration::from_secs(5),
        persistent_start_read_request: Duration::from_secs(1),
        read_request: Duration::from_secs(3),
        write: Duration::from_secs(3),
    });
    let mut tcp_rx = [0u8; 1024];
    let mut tcp_tx = [0u8; 1024];
    let mut http_buf = [0u8; 1024];

    picoserve::Server::new(&app, &config, &mut http_buf)
        .listen_and_serve(id, stack, HTTP_PORT, &mut tcp_rx, &mut tcp_tx)
        .await
        .into_never()
}
