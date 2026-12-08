//! OTA by uploading the image to `POST /update` (raw `application/octet-stream` body = app `.bin`),
//! plus the mark-valid / rollback hooks. The device never pulls firmware from a URL.
//! Spike: no auth; production OTA needs installer auth (M1).
//!
//! Flow: stream the body sector by sector into the inactive ota slot (one 4 KB static buffer, the
//! image is never held in RAM) -> `activate_next_partition` + state `New` -> reset ~1 s after the
//! reply. After boot the image must be confirmed (`/ota/confirm`, or automatically after 30 s unless
//! built with `NOVA_OTA_AUTOCONFIRM=0`). `/ota/rollback` marks the running image Invalid and resets:
//! the bootloader then boots the other slot, provided it was built with rollback support (an L3
//! question on the 4 MB units). `NOVA_OTA_FAIL_BOOT=1` builds a deliberately failing image (panics
//! 10 s after boot, never confirms) for the forced-rollback test.
//! Only the generic ESP image header is checked (magic, segment count, chip id), so non-Nova app
//! images (upstream OpenEVSE, spec 21.7) are accepted.

use core::fmt::Write as _;

use embassy_futures::select::{Either, select};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, mutex::Mutex};
use embassy_time::{Duration, Instant, Timer};
use embedded_storage::nor_flash::NorFlash;
use esp_bootloader_esp_idf::{
    ota::OtaImageState, ota_updater::OtaUpdater, partitions::PARTITION_TABLE_MAX_LEN,
};
use esp_storage::FlashStorage;
use log::{info, warn};
use picoserve::{
    extract::FromRequest,
    io::Read,
    request::{RequestBody, RequestParts},
    response::StatusCode,
};

const AUTOCONFIRM: bool = !env_is(option_env!("NOVA_OTA_AUTOCONFIRM"), b"0");
const FAIL_BOOT: bool = env_is(option_env!("NOVA_OTA_FAIL_BOOT"), b"1");

/// `str` comparison is not const-stable yet, so compare bytes.
const fn env_is(value: Option<&str>, expected: &[u8]) -> bool {
    match value {
        Some(v) => {
            let v = v.as_bytes();
            if v.len() != expected.len() {
                return false;
            }
            let mut i = 0;
            while i < v.len() {
                if v[i] != expected[i] {
                    return false;
                }
                i += 1;
            }
            true
        }
        None => false,
    }
}
const SECTOR: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub enum Command {
    Confirm,
    Rollback,
    /// Sent by a finished upload: reset after the HTTP reply had time to leave.
    Reboot,
}

static COMMANDS: Channel<CriticalSectionRawMutex, Command, 2> = Channel::new();
static STATUS: Mutex<CriticalSectionRawMutex, heapless::String<64>> =
    Mutex::new(heapless::String::new());

/// Queue a command for the OTA task (never blocks the HTTP handler).
pub fn request(command: Command) -> &'static str {
    match COMMANDS.try_send(command) {
        Ok(()) => "queued\n",
        Err(_) => "busy\n",
    }
}

static RUNNING: Mutex<CriticalSectionRawMutex, heapless::String<48>> =
    Mutex::new(heapless::String::new());

/// `<slot> <state>` of the running image, for `/status` (cached: refreshed at boot and on confirm).
pub fn running_state() -> heapless::String<48> {
    RUNNING
        .try_lock()
        .map(|s| s.clone())
        .unwrap_or_else(|_| heapless::String::new())
}

async fn refresh_running() {
    let read = with_updater(|u| (u.selected_partition(), u.current_ota_state())).await;
    let mut line = heapless::String::<48>::new();
    match read {
        Some((slot, state)) => {
            let _ = match (slot, state) {
                (Ok(slot), Ok(state)) => write!(line, "{:?} {:?}", slot, state),
                _ => write!(line, "na (unreadable)"),
            };
        }
        None => {
            let _ = write!(line, "na (ota busy)");
        }
    }
    if let Ok(mut s) = RUNNING.try_lock() {
        *s = line;
    }
}

pub fn status_line() -> heapless::String<64> {
    STATUS
        .try_lock()
        .map(|s| s.clone())
        .unwrap_or_else(|_| heapless::String::new())
}

fn set_status(args: core::fmt::Arguments<'_>) {
    info!("ota: {}", args);
    if let Ok(mut s) = STATUS.try_lock() {
        s.clear();
        let _ = s.write_fmt(args);
    }
}

#[repr(align(4))]
struct Sector([u8; SECTOR]);

/// Flash handle and scratch buffers. The mutex doubles as the "one OTA operation at a time" guard.
struct OtaHw {
    flash: FlashStorage<'static>,
    pt: [u8; PARTITION_TABLE_MAX_LEN],
    sector: Sector,
}
static HW: Mutex<CriticalSectionRawMutex, Option<OtaHw>> = Mutex::new(None);

#[cfg(feature = "esp32")]
const CHIP_ID: u16 = 0x0000;
#[cfg(feature = "esp32s3")]
const CHIP_ID: u16 = 0x0009;

/// HTTP status and short reason for a refused upload.
pub struct Reject(StatusCode, &'static str);

/// Generic `esp_image_header_t` check: magic 0xE9, 1..=16 segments, chip id of this build.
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
    if u16::from_le_bytes([chunk[12], chunk[13]]) != CHIP_ID {
        return Err("image is for another chip");
    }
    Ok(())
}

/// Log project name / version from the app descriptor (header 24 + segment header 8 = offset 32).
fn log_app_desc(chunk: &[u8]) {
    const MAGIC: [u8; 4] = 0xABCD_5432u32.to_le_bytes();
    let text = |r: core::ops::Range<usize>| {
        let b = &chunk[r];
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        core::str::from_utf8(&b[..end]).unwrap_or("?")
    };
    if chunk.len() >= 112 && chunk[32..36] == MAGIC {
        info!(
            "ota: incoming image project={:?} version={:?}",
            text(80..112),
            text(48..80)
        );
    } else {
        info!("ota: incoming image has no app descriptor");
    }
}

/// Fill `buf` from the body; shorter only at the end of the body.
async fn read_full<R: Read>(body: &mut R, buf: &mut [u8]) -> Result<usize, ()> {
    let mut len = 0;
    while len < buf.len() {
        match body.read(&mut buf[len..]).await {
            Ok(0) => break,
            Ok(n) => len += n,
            Err(_) => return Err(()),
        }
    }
    Ok(len)
}

async fn upload<R: Read>(mut body: R, content_length: usize) -> Result<usize, Reject> {
    let bad = |m| Reject(StatusCode::BAD_REQUEST, m);
    let Ok(mut guard) = HW.try_lock() else {
        return Err(Reject(
            StatusCode::CONFLICT,
            "another OTA operation is running",
        ));
    };
    let Some(OtaHw { flash, pt, sector }) = guard.as_mut() else {
        return Err(Reject(StatusCode::SERVICE_UNAVAILABLE, "ota not ready"));
    };
    if content_length == 0 {
        return Err(Reject(
            StatusCode::LENGTH_REQUIRED,
            "Content-Length required",
        ));
    }
    let mut updater = OtaUpdater::new(flash, pt)
        .map_err(|_| Reject(StatusCode::INTERNAL_SERVER_ERROR, "no ota layout"))?;
    let (mut region, slot) = updater
        .next_partition()
        .map_err(|_| Reject(StatusCode::INTERNAL_SERVER_ERROR, "no ota slot"))?;
    let capacity = region.capacity();
    if content_length > capacity {
        return Err(Reject(
            StatusCode::PAYLOAD_TOO_LARGE,
            "image larger than the slot",
        ));
    }

    // Validate the header before anything is erased.
    let mut filled = read_full(&mut body, &mut sector.0)
        .await
        .map_err(|()| bad("read error"))?;
    check_image_header(&sector.0[..filled]).map_err(bad)?;
    log_app_desc(&sector.0[..filled]);
    set_status(format_args!(
        "uploading {} bytes to slot {:?} (capacity {})",
        content_length, slot, capacity
    ));

    let mut nor = region
        .as_nor_flash()
        .map_err(|_| Reject(StatusCode::INTERNAL_SERVER_ERROR, "flash error"))?;
    let mut total = 0usize;
    loop {
        if total + filled > content_length {
            return Err(bad("body longer than Content-Length"));
        }
        // Pad the final partial sector with the erased value; word-aligned length.
        sector.0[filled..].fill(0xFF);
        let offset = total as u32;
        nor.erase(offset, offset + SECTOR as u32)
            .map_err(|_| Reject(StatusCode::INTERNAL_SERVER_ERROR, "flash erase failed"))?;
        nor.write(offset, &sector.0[..])
            .map_err(|_| Reject(StatusCode::INTERNAL_SERVER_ERROR, "flash write failed"))?;
        total += filled;
        if total >= content_length {
            break;
        }
        // Keep the executor (Wi-Fi, HTTP) alive between 4 KB flash operations.
        Timer::after(Duration::from_millis(1)).await;
        filled = read_full(&mut body, &mut sector.0)
            .await
            .map_err(|()| bad("read error"))?;
        if filled == 0 {
            return Err(bad("truncated body"));
        }
    }
    // Not activated on any error above: the running slot stays the boot slot.
    updater
        .activate_next_partition()
        .and_then(|()| updater.set_current_ota_state(OtaImageState::New))
        .map_err(|_| Reject(StatusCode::INTERNAL_SERVER_ERROR, "slot switch failed"))?;
    set_status(format_args!("wrote {} bytes, boot slot switched", total));
    Ok(total)
}

/// Extractor that streams the request body into the inactive slot (picoserve gives it the body reader).
pub struct Uploaded;

impl<'r, State> FromRequest<'r, State> for Uploaded {
    type Rejection = (StatusCode, &'static str);

    async fn from_request<R: Read>(
        _state: &'r State,
        _parts: RequestParts<'r>,
        body: RequestBody<'r, R>,
    ) -> Result<Self, Self::Rejection> {
        let len = body.content_length();
        // Long timeout: erasing and writing 4 KB sectors is slow compared with the 3 s request default.
        let reader = body
            .reader()
            .with_different_timeout(Duration::from_secs(60));
        match upload(reader, len).await {
            Ok(_) => {
                let _ = COMMANDS.try_send(Command::Reboot);
                Ok(Uploaded)
            }
            Err(Reject(code, msg)) => {
                warn!("ota: upload refused: {} {}", code, msg);
                Err((code, msg))
            }
        }
    }
}

#[embassy_executor::task]
pub async fn ota_task(flash: FlashStorage<'static>) -> ! {
    match HW.try_lock() {
        Ok(mut hw) => {
            *hw = Some(OtaHw {
                flash,
                pt: [0; PARTITION_TABLE_MAX_LEN],
                sector: Sector([0xFF; SECTOR]),
            })
        }
        Err(_) => unreachable!("HW is only locked by the OTA task and uploads after init"),
    }
    let unconfirmed = with_updater(|u| u.current_ota_state())
        .await
        .is_some_and(|s| matches!(s, Ok(OtaImageState::New | OtaImageState::PendingVerify)));
    refresh_running().await;
    match with_updater(|u| u.current_ota_state()).await {
        Some(Ok(state)) => set_status(format_args!("boot state {:?}", state)),
        Some(Err(e)) => set_status(format_args!("boot state unreadable: {:?}", e)),
        None => set_status(format_args!("no ota layout")),
    }

    if FAIL_BOOT {
        // Deliberately failing image: crash before ever confirming.
        Timer::after(Duration::from_secs(10)).await;
        panic!("NOVA_OTA_FAIL_BOOT: deliberate failure to test rollback");
    }

    // One-shot: a completed future must not be polled again, so use a deadline, not a pinned timer.
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut auto_confirm = unconfirmed && AUTOCONFIRM;

    loop {
        let command = if auto_confirm {
            match select(COMMANDS.receive(), Timer::at(deadline)).await {
                Either::First(c) => c,
                Either::Second(()) => Command::Confirm,
            }
        } else {
            COMMANDS.receive().await
        };
        match command {
            Command::Confirm => {
                auto_confirm = false;
                match with_updater(|u| u.set_current_ota_state(OtaImageState::Valid)).await {
                    Some(Ok(())) => {
                        set_status(format_args!("image confirmed valid"));
                        refresh_running().await;
                    }
                    Some(Err(e)) => set_status(format_args!("confirm failed: {:?}", e)),
                    None => set_status(format_args!("confirm skipped: OTA busy")),
                }
            }
            Command::Rollback => {
                match with_updater(|u| u.set_current_ota_state(OtaImageState::Invalid)).await {
                    Some(Ok(())) => set_status(format_args!("marked invalid, resetting")),
                    Some(Err(e)) => set_status(format_args!("mark invalid failed: {:?}", e)),
                    None => set_status(format_args!("rollback skipped: OTA busy")),
                }
                Timer::after(Duration::from_millis(300)).await;
                esp_hal::system::software_reset();
            }
            Command::Reboot => {
                Timer::after(Duration::from_secs(1)).await;
                esp_hal::system::software_reset();
            }
        }
    }
}

/// Run `f` with an `OtaUpdater` on the shared flash, or `None` if an upload holds it.
async fn with_updater<T>(f: impl FnOnce(&mut OtaUpdater<'_, '_>) -> T) -> Option<T> {
    let mut guard = HW.try_lock().ok()?;
    let OtaHw { flash, pt, .. } = guard.as_mut()?;
    let mut updater = OtaUpdater::new(flash, pt).ok()?;
    Some(f(&mut updater))
}
