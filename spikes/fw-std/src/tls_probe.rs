//! One HTTPS GET with the ESP-IDF certificate bundle; heap before / during / after (D6).
use crate::{diag, state};
use log::{info, warn};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

/// Wait for Wi-Fi and wall-clock time (certificate validity needs it), then probe once.
pub fn spawn(url: &'static str) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("tls".into())
        .stack_size(12 * 1024)
        .spawn(move || {
            while !state::STA_UP.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            wait_sntp();
            let stats = probe_measured(url);
            if let Ok(mut t) = state::TLS.lock() {
                *t = stats;
            }
            diag::log_stack("tls");
        })?;
    Ok(())
}

/// Run the probe with a 10 ms free-heap sampler alongside, so the minimum includes the handshake peak.
/// Figures are reported only for a successful probe (`/status` contract: `na` otherwise).
fn probe_measured(url: &str) -> state::TlsStats {
    let stop = Arc::new(AtomicBool::new(false));
    let low = Arc::new(AtomicU32::new(u32::MAX));
    let sampler = {
        let (stop, low) = (stop.clone(), low.clone());
        std::thread::Builder::new()
            .name("tls-heap".into())
            .stack_size(2048)
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    low.fetch_min(diag::free_heap(), Ordering::Relaxed);
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            })
            .ok()
    };
    let before = diag::free_heap();
    let outcome = probe(url);
    let after = diag::free_heap();
    stop.store(true, Ordering::Relaxed);
    if let Some(h) = sampler {
        let _ = h.join();
    }
    let min = low.load(Ordering::Relaxed).min(before).min(after);
    match outcome {
        Ok(n) => {
            info!("tls: GET {url} ok, {n} body bytes read; heap before={before} min={min} after={after}");
            state::TlsStats {
                result: Some(Ok(())),
                before: Some(before),
                min: Some(min),
                after: Some(after),
            }
        }
        Err(e) => {
            warn!("tls: GET {url} failed: {e:?}");
            state::TlsStats {
                result: Some(Err(format!("{e}"))),
                ..Default::default()
            }
        }
    }
}

fn wait_sntp() {
    use esp_idf_svc::sntp::{EspSntp, SyncStatus};
    match EspSntp::new_default() {
        Ok(sntp) => {
            for _ in 0..20 {
                if sntp.get_sync_status() == SyncStatus::Completed {
                    info!("sntp: synced");
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            // Keep the SNTP service running for the process lifetime.
            core::mem::forget(sntp);
        }
        Err(e) => warn!("sntp: {e:?}"),
    }
}

#[cfg(feature = "tls")]
fn probe(url: &str) -> anyhow::Result<usize> {
    use embedded_svc::http::client::Client;
    use esp_idf_svc::http::client::{Configuration, EspHttpConnection};

    diag::log_heap("tls:before");
    let conn = EspHttpConnection::new(&Configuration {
        crt_bundle_attach: Some(esp_idf_svc::sys::esp_crt_bundle_attach),
        timeout: Some(std::time::Duration::from_secs(15)),
        ..Default::default()
    })?;
    let mut client = Client::wrap(conn);
    let mut resp = client.get(url)?.submit()?;
    // Handshake is done and the session is alive here: this is the "during" measurement.
    diag::log_heap("tls:during");
    info!("tls: status {}", resp.status());
    let mut buf = [0u8; 1024];
    let mut total = 0;
    while total < 8 * 1024 {
        let n = resp.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n;
    }
    diag::log_heap("tls:during-after-read");
    drop(resp);
    drop(client);
    diag::log_heap("tls:after");
    Ok(total)
}

#[cfg(not(feature = "tls"))]
fn probe(_url: &str) -> anyhow::Result<usize> {
    anyhow::bail!("built without the `tls` feature")
}
