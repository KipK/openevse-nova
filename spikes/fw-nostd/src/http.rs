//! picoserve: `GET /` (text), `GET /status` (heap + Wi-Fi), `GET /ws` (WebSocket echo), and the
//! OTA upload (`POST /update`) and confirm/rollback hooks. Two tasks per stack (STA and AP), one connection each.

use alloc::{format, string::String};
use core::convert::Infallible;
use core::sync::atomic::Ordering;

use embassy_net::Stack;
use embassy_time::Duration;
use picoserve::{
    Router,
    response::ws::{
        Message, ReadMessageError, SocketRx, SocketTx, WebSocketCallback, WebSocketUpgrade,
    },
    routing::{PathRouter, get, post},
};

use crate::{heap, ota, wifi};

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
<p><a href=/status>status</a></p><h2>firmware upload</h2>\
<input type=file id=f><button onclick=up()>upload</button> <span id=m></span>\
<script>function up(){var x=document.getElementById('f').files[0];if(!x)return;\
m.textContent='uploading...';fetch('/update',{method:'POST',\
headers:{'Content-Type':'application/octet-stream'},body:x})\
.then(r=>r.text().then(t=>m.textContent=r.status+' '+t))\
.catch(e=>m.textContent='error '+e)}</script>";

async fn status() -> String {
    format!(
        "free_heap={}\nap_fallback={}\nota={}\n",
        heap::free(),
        wifi::AP_ACTIVE.load(Ordering::Relaxed),
        ota::status_line(),
    )
}

fn app() -> Router<impl PathRouter> {
    Router::new()
        .route("/", get(|| async { (CONTENT_TYPE_HTML, INDEX_HTML) }))
        .route("/status", get(status))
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
