//! HTTP GET `/`, provisioning POST `/prov`, OTA upload POST `/update`, WebSocket echo `/ws` (D6).
use crate::{creds, diag, ota_app, state};
use anyhow::Result;
use embedded_svc::http::{Headers, Method};
use embedded_svc::io::{Read, Write};
use embedded_svc::ws::FrameType;
use esp_idf_svc::http::server::{Configuration, EspHttpServer};
use log::{info, warn};
use std::sync::atomic::Ordering;

const MAX_BODY: usize = 256;

fn page() -> String {
    let ip = state::STA_IP.lock().map(|s| s.clone()).unwrap_or_default();
    format!(
        "<!doctype html><title>nova fw-std</title><h1>nova fw-std spike</h1>\
         <p>sta_up={} ip={ip} ap_up={} uptime_ms={}</p>\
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
        ..Default::default()
    })?;

    server.fn_handler("/", Method::Get, |req| -> Result<()> {
        req.into_ok_response()?.write_all(page().as_bytes())?;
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
    info!("http: server up (GET /, POST /prov, POST /update, WS /ws)");
    Ok(server)
}
