//! OTA from an HTTP URL (EspOta) and mark-valid / rollback handling (D6, D8d).
use crate::{diag, state};
use anyhow::{bail, Result};
use embedded_svc::http::client::Client;
use esp_idf_svc::http::client::{Configuration, EspHttpConnection};
use esp_idf_svc::ota::EspOta;
use log::{error, info, warn};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static BUSY: AtomicBool = AtomicBool::new(false);
/// The new image must prove itself for this long before it is marked valid.
const VALIDATE_AFTER: Duration = Duration::from_secs(30);

pub fn log_boot_state() {
    match EspOta::new() {
        Ok(ota) => {
            info!(
                "ota: running={:?}",
                ota.get_running_slot().map(|s| (s.label, s.state))
            );
            info!(
                "ota: next update slot={:?}",
                ota.get_update_slot().map(|s| s.label)
            );
            info!(
                "ota: last invalid={:?}",
                ota.get_last_invalid_slot().map(|s| s.map(|s| s.label))
            );
        }
        Err(e) => warn!("ota: cannot open: {e:?}"),
    }
}

/// After the health checks (Wi-Fi or AP up, HTTP server up) hold for `VALIDATE_AFTER`,
/// mark the running slot valid. If the image crashes before that, the bootloader rolls back.
pub fn spawn_mark_valid() -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("ota-valid".into())
        .stack_size(4096)
        .spawn(|| {
            std::thread::sleep(VALIDATE_AFTER);
            let healthy = state::HTTP_UP.load(Ordering::Relaxed)
                && (state::STA_UP.load(Ordering::Relaxed) || state::AP_UP.load(Ordering::Relaxed));
            if !healthy {
                warn!("ota: health check failed, NOT marking valid (rollback on next reset)");
                return;
            }
            match EspOta::new().and_then(|mut o| o.mark_running_slot_valid()) {
                Ok(()) => info!("ota: running slot marked valid"),
                Err(e) => error!("ota: mark valid failed: {e:?}"),
            }
            diag::log_stack("ota-valid");
        })?;
    Ok(())
}

/// Start an OTA download in a background thread. Returns false if one is already running.
pub fn start_from_url(url: &str) -> bool {
    if !(url.starts_with("http://") || url.starts_with("https://")) || url.len() > 200 {
        return false;
    }
    if BUSY.swap(true, Ordering::AcqRel) {
        return false;
    }
    let url = url.to_string();
    let spawned = std::thread::Builder::new()
        .name("ota".into())
        .stack_size(8192)
        .spawn(move || {
            match run(&url) {
                Ok(()) => {
                    info!("ota: complete, restarting");
                    std::thread::sleep(Duration::from_secs(1));
                    esp_idf_svc::hal::reset::restart();
                }
                Err(e) => error!("ota: failed: {e:?}"),
            }
            BUSY.store(false, Ordering::Release);
        });
    if spawned.is_err() {
        BUSY.store(false, Ordering::Release);
        return false;
    }
    true
}

fn run(url: &str) -> Result<()> {
    diag::log_heap("ota:start");
    let conn = EspHttpConnection::new(&Configuration {
        buffer_size: Some(2048),
        timeout: Some(Duration::from_secs(20)),
        #[cfg(feature = "tls")]
        crt_bundle_attach: Some(esp_idf_svc::sys::esp_crt_bundle_attach),
        ..Default::default()
    })?;
    let mut client = Client::wrap(conn);
    let mut resp = client.get(url)?.submit()?;
    if resp.status() != 200 {
        bail!("http status {}", resp.status());
    }
    let size = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<usize>().ok());
    info!("ota: downloading {size:?} bytes");
    let mut ota = EspOta::new()?;
    let mut update = match size {
        Some(n) => ota.initiate_update_with_known_size(n)?,
        None => ota.initiate_update()?,
    };
    let mut buf = [0u8; 2048];
    let mut total = 0usize;
    loop {
        let n = match resp.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                let _ = update.abort();
                bail!("read error after {total} bytes: {e:?}");
            }
        };
        if n == 0 {
            break;
        }
        if let Err(e) = update.write(&buf[..n]) {
            let _ = update.abort();
            bail!("flash write error after {total} bytes: {e:?}");
        }
        total += n;
    }
    update.complete()?;
    info!("ota: {total} bytes written, boot slot switched");
    diag::log_heap("ota:done");
    diag::log_stack("ota");
    Ok(())
}
