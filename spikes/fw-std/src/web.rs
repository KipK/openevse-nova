//! HTTP GET `/`, provisioning POST `/prov`, OTA upload POST `/update`, WebSocket echo `/ws` (D6).
use crate::{creds, diag, logbuf, ota_app, state};
use anyhow::Result;
use embedded_svc::http::{Headers, Method};
use embedded_svc::io::{Read, Write};
use embedded_svc::ws::FrameType;
use esp_idf_svc::hal::cpu::Core;
use esp_idf_svc::http::server::{Configuration, EspHttpServer};
use log::{info, warn};
use std::fmt::Write as _;
use std::sync::atomic::Ordering;

const MAX_BODY: usize = 256;

fn page() -> String {
    let ip = state::STA_IP.lock().map(|s| s.clone()).unwrap_or_default();
    format!(
        "<!doctype html><title>nova fw-std</title><h1>nova fw-std spike</h1>\
         <p>sta_up={} ip={ip} ap_up={} uptime_ms={} <a href=/status>status</a> <a href=/log>log</a></p>\
         <form method=post action=/prov>ssid <input name=ssid> psk <input name=psk type=password>\
         <button>save + reboot</button></form>\
         <h2>firmware upload</h2>\
         <input type=file id=f><button onclick=up()>upload</button> <span id=m></span>\
         <script>function up(){{var x=document.getElementById('f').files[0];if(!x)return;\
         m.textContent='uploading...';fetch('/update',{{method:'POST',\
         headers:{{'Content-Type':'application/octet-stream'}},body:x}})\
         .then(r=>r.text().then(t=>m.textContent=r.status+' '+t))\
         .catch(e=>m.textContent='error '+e)}}</script>",
        state::STA_UP.load(Ordering::Relaxed),
        state::AP_UP.load(Ordering::Relaxed),
        diag::uptime_ms()
    )
}

/// `<crate version>+<git short hash>`; the hash is absent when git was unavailable at build time.
pub fn version() -> String {
    match option_env!("NOVA_GIT") {
        Some(g) => format!("{}+{g}", env!("CARGO_PKG_VERSION")),
        None => env!("CARGO_PKG_VERSION").to_string(),
    }
}

fn na<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(|| "na".to_string(), |v| v.to_string())
}

/// `GET /status`: `key=value` lines, same keys as fw-nostd.
fn status() -> String {
    let load = |a: &std::sync::atomic::AtomicU32| a.load(Ordering::Relaxed);
    let tls = state::TLS.lock().map(|t| t.clone()).unwrap_or_default();
    let tls_result = match &tls.result {
        None => "pending".to_string(),
        Some(Ok(())) => "ok".to_string(),
        Some(Err(e)) => {
            let e: String = e.chars().filter(|c| !c.is_control()).take(80).collect();
            format!("err:{e}")
        }
    };
    let ip = state::STA_IP.lock().map(|s| s.clone()).unwrap_or_default();
    let gv = state::RAPI_LAST_GV
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();
    let (log_first, log_last) = logbuf::bounds();
    let mut s = String::with_capacity(768);
    let _ = write!(
        s,
        "spike=fw-std\nversion={}\nuptime_ms={}\nfree_heap={}\nmin_free_heap={}\n\
         tls_result={tls_result}\ntls_heap_before={}\ntls_heap_min={}\ntls_heap_after={}\n\
         sta_up={}\nsta_ip={}\nsta_reconnects={}\nap_fallback_up={}\nota_state={}\n\
         rapi_tx={}\nrapi_rx={}\nrapi_timeouts={}\nrapi_last_gv={}\n\
         rapi_core={}\nrapi_rtt_max_ms={}\nrapi_gap_max_ms={}\n\
         log_first_seq={log_first}\nlog_last_seq={log_last}\n",
        version(),
        diag::uptime_ms(),
        diag::free_heap(),
        diag::min_free_heap(),
        na(tls.before),
        na(tls.min),
        na(tls.after),
        state::STA_UP.load(Ordering::Relaxed),
        if ip.is_empty() { "na" } else { &ip },
        load(&state::STA_UPS).saturating_sub(1),
        state::AP_UP.load(Ordering::Relaxed),
        ota_app::running_state(),
        load(&state::RAPI_TX),
        load(&state::RAPI_RX_LINES),
        load(&state::RAPI_TIMEOUTS),
        if gv.is_empty() { "na" } else { &gv },
        match load(&state::RAPI_CORE) {
            u32::MAX => "na".to_string(),
            core => core.to_string(),
        },
        load(&state::RAPI_RTT_MAX_MS),
        load(&state::RAPI_GAP_MAX_MS),
    );
    s
}

/// `since=<n>` from a request URI (default 0; unparsable counts as 0).
fn since(uri: &str) -> u32 {
    uri.split_once('?')
        .and_then(|(_, q)| q.split('&').find_map(|kv| kv.strip_prefix("since=")))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// `GET /log?since=<n>`: lines with seq > n, oldest first, `<seq> <line>`; a `# gap` line first if
/// lines were evicted. Streams from the ring one line at a time: the ring lock is never held while writing.
fn write_log<W: Write>(out: &mut W, after: u32) -> Result<(), W::Error> {
    let mut cur = after;
    let mut line = [0u8; logbuf::MAX_LINE];
    let mut chunk = String::with_capacity(1024);
    while let Some((seq, n)) = logbuf::next_after(cur, &mut line) {
        if seq > cur.saturating_add(1) {
            let _ = writeln!(
                chunk,
                "{} # gap: lines {}..{} lost",
                seq - 1,
                cur + 1,
                seq - 1
            );
        }
        let _ = writeln!(chunk, "{seq} {}", String::from_utf8_lossy(&line[..n]));
        cur = seq;
        if chunk.len() > 768 {
            out.write_all(chunk.as_bytes())?;
            chunk.clear();
        }
    }
    out.write_all(chunk.as_bytes())
}

/// Minimal `application/x-www-form-urlencoded` field lookup (spike: no %-decoding of `+`/`%`).
fn field<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    body.split('&')
        .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
}

fn read_body<R: Read>(req: &mut R) -> Result<String> {
    let mut buf = [0u8; MAX_BODY];
    let mut len = 0;
    while len < buf.len() {
        let n = req
            .read(&mut buf[len..])
            .map_err(|_| anyhow::anyhow!("read"))?;
        if n == 0 {
            break;
        }
        len += n;
    }
    Ok(String::from_utf8_lossy(&buf[..len]).into_owned())
}

pub fn start(nvs: creds::SharedNvs) -> Result<EspHttpServer<'static>> {
    let mut server = EspHttpServer::new(&Configuration {
        stack_size: 12288,
        // Network side stays on core 0; core 1 belongs to the RAPI thread (D6 dual-core layout).
        core: Some(Core::Core0),
        ..Default::default()
    })?;

    server.fn_handler("/", Method::Get, |req| -> Result<()> {
        req.into_ok_response()?.write_all(page().as_bytes())?;
        Ok(())
    })?;

    server.fn_handler("/status", Method::Get, |req| -> Result<()> {
        let mut resp = req.into_response(200, None, &[("Content-Type", "text/plain")])?;
        resp.write_all(status().as_bytes())?;
        Ok(())
    })?;

    // X-Log-Last / X-Uptime-Ms let pull-log.sh notice a reboot (seq restarts at 1, uptime drops).
    server.fn_handler("/log", Method::Get, |req| -> Result<()> {
        let after = since(req.uri());
        let last = logbuf::bounds().1.to_string();
        let up = diag::uptime_ms().to_string();
        let mut resp = req.into_response(
            200,
            None,
            &[
                ("Content-Type", "text/plain"),
                ("X-Log-Last", &last),
                ("X-Uptime-Ms", &up),
            ],
        )?;
        write_log(&mut resp, after).map_err(|e| anyhow::anyhow!("log write: {e:?}"))?;
        Ok(())
    })?;

    server.fn_handler("/prov", Method::Post, move |mut req| -> Result<()> {
        let body = read_body(&mut req)?;
        match (field(&body, "ssid"), field(&body, "psk")) {
            (Some(ssid), Some(psk)) if !ssid.is_empty() && ssid.len() <= 32 && psk.len() <= 64 => {
                creds::store(&nvs, ssid, psk)?;
                req.into_ok_response()?.write_all(b"saved, rebooting")?;
                info!("prov: credentials stored, rebooting");
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    esp_idf_svc::hal::reset::restart();
                });
            }
            _ => {
                req.into_status_response(400)?.write_all(b"bad ssid/psk")?;
            }
        }
        Ok(())
    })?;

    // Contract: raw `application/octet-stream` body = the .bin app image (not multipart).
    // Spike: no auth. Production OTA needs installer auth (M1).
    server.fn_handler("/update", Method::Post, |mut req| -> Result<()> {
        let len = req.content_len();
        match ota_app::receive(&mut req, len) {
            Ok(n) => {
                req.into_ok_response()?.write_all(b"rebooting")?;
                info!("ota: {n} B accepted, rebooting");
                ota_app::reboot_soon();
            }
            Err(ota_app::Reject(status, msg)) => {
                warn!("ota: upload refused: {status} {msg}");
                req.into_status_response(status)?
                    .write_all(msg.as_bytes())?;
            }
        }
        Ok(())
    })?;

    // Echo every text/binary frame back. recv(&mut []) first reports the frame length.
    server.ws_handler(
        "/ws",
        None,
        |ws| -> Result<(), esp_idf_svc::sys::EspError> {
            if ws.is_new() {
                info!("ws: session {} opened", ws.session());
                return Ok(());
            }
            if ws.is_closed() {
                info!("ws: session closed");
                return Ok(());
            }
            let (frame_type, len) = ws.recv(&mut [])?;
            info!("ws: frame {frame_type:?} len={len}");
            if len > MAX_BODY {
                warn!("ws: frame of {len} bytes refused");
                ws.send(FrameType::Close, &[])?;
                return Ok(());
            }
            let mut buf = [0u8; MAX_BODY + 1];
            ws.recv(&mut buf[..len])?;
            ws.send(frame_type, &buf[..len])?;
            info!("ws: echoed {len} bytes");
            Ok(())
        },
    )?;

    state::HTTP_UP.store(true, Ordering::Relaxed);
    info!("http: server up (GET /, /status, /log, POST /prov, POST /update, WS /ws)");
    Ok(server)
}
