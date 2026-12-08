//! OTA by uploading the image to `POST /update` (EspOta) and mark-valid / rollback handling (D6, D8d).
//! The device never pulls firmware from a URL. Production OTA needs installer auth (M1); the spike has none.
use crate::{diag, state};
use embedded_svc::io::Read;
use esp_idf_svc::ota::EspOta;
use log::{error, info, warn};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// HTTP status + short reason for a refused upload.
pub struct Reject(pub u16, pub String);

fn reject(status: u16, msg: impl Into<String>) -> Reject {
    Reject(status, msg.into())
}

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

/// `<slot label> <state>` of the running slot, for `/status`.
pub fn running_state() -> String {
    match EspOta::new().and_then(|o| o.get_running_slot()) {
        Ok(s) => format!("{} {:?}", s.label, s.state),
        Err(e) => format!("na ({e:?})"),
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

/// Cleared on drop, so every error path releases the slot for the next upload.
struct BusyGuard;

impl BusyGuard {
    fn acquire() -> Option<Self> {
        (!BUSY.swap(true, Ordering::AcqRel)).then_some(Self)
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

/// Generic ESP image header check (`esp_image_header_t`): magic 0xE9 and 1..=16 segments.
/// Deliberately not Nova-specific: images of other ESP32 apps (upstream OpenEVSE) must pass (spec 21.7).
fn check_image_header(chunk: &[u8]) -> Result<(), &'static str> {
    if chunk.len() < 24 {
        return Err("too short for an ESP image");
    }
    if chunk[0] != 0xE9 {
        return Err("not an ESP image (bad magic)");
    }
    if !(1..=16).contains(&chunk[1]) {
        return Err("not an ESP image (bad segment count)");
    }
    Ok(())
}

/// Log the app descriptor (header 24 + segment header 8 = offset 32) when present; informational only.
fn log_app_desc(chunk: &[u8]) {
    const MAGIC: u32 = 0xABCD_5432;
    let text = |r: core::ops::Range<usize>| {
        let b = &chunk[r];
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        String::from_utf8_lossy(&b[..end]).into_owned()
    };
    if chunk.len() >= 112 && chunk[32..36] == MAGIC.to_le_bytes() {
        info!(
            "ota: incoming image project={:?} version={:?}",
            text(80..112),
            text(48..80)
        );
    } else {
        info!("ota: incoming image has no app descriptor");
    }
}

fn read_full<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<usize, R::Error> {
    let mut len = 0;
    while len < buf.len() {
        let n = r.read(&mut buf[len..])?;
        if n == 0 {
            break;
        }
        len += n;
    }
    Ok(len)
}

fn next_slot_size() -> usize {
    // SAFETY: NULL asks for the partition after the running one; the result is null or static.
    let p = unsafe { esp_idf_svc::sys::esp_ota_get_next_update_partition(core::ptr::null()) };
    if p.is_null() {
        0
    } else {
        // SAFETY: non-null partition descriptors live for the whole program.
        unsafe { (*p).size as usize }
    }
}

/// Stream the request body into the inactive slot and make it the boot slot. The caller replies
/// and reboots on `Ok`. Never holds more than one 2 KB chunk in RAM.
pub fn receive<R: Read>(body: &mut R, content_len: Option<u64>) -> Result<usize, Reject> {
    let Some(_guard) = BusyGuard::acquire() else {
        return Err(reject(409, "another upload is in progress"));
    };
    let len = match content_len {
        Some(n) if n > 0 => n as usize,
        _ => return Err(reject(411, "Content-Length required")),
    };
    let slot = next_slot_size();
    if len > slot {
        return Err(reject(413, format!("image {len} B > slot {slot} B")));
    }
    diag::log_heap("ota:start");
    let mut buf = [0u8; 2048];
    // Validate the header before the slot is touched (esp_ota_begin erases it).
    let mut n = read_full(body, &mut buf).map_err(|e| reject(400, format!("read: {e:?}")))?;
    check_image_header(&buf[..n]).map_err(|m| reject(400, m))?;
    log_app_desc(&buf[..n]);

    let mut ota = EspOta::new().map_err(|e| reject(503, format!("ota busy: {e:?}")))?;
    let mut update = ota
        .initiate_update_with_known_size(len)
        .map_err(|e| reject(500, format!("begin: {e:?}")))?;
    let mut total = 0usize;
    while n > 0 {
        total += n;
        if total > len {
            return Err(reject(400, "body longer than Content-Length"));
        }
        update
            .write(&buf[..n])
            .map_err(|e| reject(400, format!("flash write at {total}: {e:?}")))?;
        if total == len {
            break;
        }
        n = body
            .read(&mut buf)
            .map_err(|e| reject(400, format!("read at {total}: {e:?}")))?;
    }
    if total != len {
        return Err(reject(400, format!("truncated: {total}/{len} B")));
    }
    // esp_ota_end validates the whole image (checksum, chip id); dropping `update` aborts on error.
    update
        .complete()
        .map_err(|e| reject(400, format!("image rejected: {e:?}")))?;
    info!("ota: {total} bytes written, boot slot switched");
    diag::log_heap("ota:done");
    diag::log_stack("ota-upload");
    Ok(total)
}

/// Reboot into the new image after the HTTP reply had time to leave.
pub fn reboot_soon() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(1));
        esp_idf_svc::hal::reset::restart();
    });
}
