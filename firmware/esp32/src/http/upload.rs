//! `POST /api/v1/installer/firmware` (change `m1-ota`, task 3.1, design D2, D4, D5): the HTTP
//! side of a firmware update. `http.rs` branches here before `read_body`, in a future of its own
//! on the heap (`try_box_with`), so the connection tasks' static futures do not grow and no other
//! route pays for the parser.
//!
//! The order (design D2): `api::firmware_update::admit` on the headers alone (the update latch and
//! a hub `Upload` slot are taken there), the step-up PIN hashed in steps outside the lock with a
//! yield between them (as the login, `auth.rs`) unless the Firmware page is open
//! (`m3-settings-by-subject` D7: no session, no PIN), the work block, then the body streamed
//! through the image parser into 4 KiB sectors, each handed to the `config` task with the block
//! and awaited back (`ota::Mailbox`), then the switch in the `config` task and the 202.
//!
//! `m2-ota-not-while-charging` (design D3, D7): once the upload has its proof (the PIN matched, or
//! the page is open), in one synchronous step, the charge is checked again on the latest snapshot
//! and the update hold is raised through the `Upload`'s token (`matched`), then core 1 is woken. A
//! wait of at most 3000 ms for the proof that the controller sleeps follows (`wait_for_proof`),
//! then the MQTT yield below, then the work block is taken with the held or the full reserve; the
//! reserve travels to the `config` task in the block. A foreign upload takes no hold, waits for no proof and keeps the full reserve. The
//! whole order: PIN (protected page only), `matched`, proof wait, MQTT yield, work block.
//!
//! Bounds: the body reader's deadline is replaced by 300 s for the whole upload, and each read has
//! its own 10 s; either ends the update with 400 `invalid_body` and nothing switched. Every answer
//! closes the connection: a refusal before the body is read is written once picoserve has drained
//! it until the 5 s request deadline, one during the body at once (the client may see a reset).
//!
//! MQTT yield (change `m2-mqtt-client` task 5.6, design D5): `fw::admit` counts the heap the MQTT
//! session holds as free; after the proof wait, the upload takes the MQTT resume token and waits at
//! most 500 ms (20 ms polls) for the session to hold no heap, at once when it holds none, never on
//! the `yielded` status; then the work block as before. Held bytes not 0 in time: 503 `busy`.
//!
//! Exit paths: the `Upload` (latch and hub slot), the MQTT resume token, the progress and the work
//! block are values of this future, dropped on every return; once the switch request has gone, the
//! `config` task owns the `Upload`, the token and the outcome. The 202's restart token
//! (`reset_path::Held`) is dropped once the answer is written, or after 2000 ms of writing, or when
//! the write fails.

use embassy_futures::select::{Either, select};
use embassy_futures::yield_now;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use heapless::String;
use log::{info, warn};
use picoserve::ResponseSent;
use picoserve::io::Read;
use picoserve::request::{RequestBodyConnection, RequestParts};
use picoserve::response::{IntoResponse, Response, ResponseWriter, StatusCode};

use api::error::ApiError;
use api::firmware_update::{
    self as fw, ACCEPTED_BUF, ChargerView, ContentLength, Heap, Unit, UploadCheck, UploadProof,
    render_accepted, vehicle_check,
};
use api::installer_auth::PinCheckStep;
use api::pin::STEP_ITERATIONS;
use api::render::Reply;
use api::state::Snapshot;
use nvs_map::{AppDescriptor, ChipTarget, ImageParser, ImageRefusal};

use super::{Api, UNUSABLE, Wanted, error_reply};
use crate::assets::{self, Payload};
use crate::auth::with_auth;
use crate::mqtt::{self, ResumeToken};
use crate::ota::{self, Block, ProgressShown};
use crate::reset_path::Held;
use crate::shared::{CORE1_WAKE, SLOTS, SNAPSHOT, status_reading};

/// The whole upload (design D2).
const TOTAL_TIMEOUT: Duration = Duration::from_secs(300);
/// No body byte for this long ends the upload.
const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
/// The 202 holds the restart token at most this long (design D2).
const ACCEPTED_WRITE_MS: u64 = 2000;
/// The longest wait for the proof that the hold put the controller to sleep (design D7). One
/// `$FS` reply timeout (2000 ms) plus a reading.
const PROOF_WAIT_MS: u64 = 3000;
/// How often the wait reads the snapshot (core 1 publishes every 500 ms).
const PROOF_POLL_MS: u64 = 250;
const SECTOR: usize = nvs_map::FLASH_SECTOR;
/// The longest wait for the MQTT session's memory (m2-mqtt-client D5 step 3), and its poll period.
const YIELD_WAIT: Duration = Duration::from_millis(500);
const YIELD_POLL: Duration = Duration::from_millis(20);

#[cfg(feature = "esp32")]
const CHIP_ID: u16 = nvs_map::CHIP_ESP32;
#[cfg(feature = "esp32s3")]
const CHIP_ID: u16 = nvs_map::CHIP_ESP32S3;

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// The latest charger snapshot, copied (never held across an `.await`).
fn latest() -> Option<Snapshot> {
    SNAPSHOT.lock(|s| s.get())
}

/// `snapshot` as the rule of `api::firmware_update` reads it: with the charger's clock, which is
/// this one (core 1 stamps its snapshots with the same `Instant`), not the lockout's.
fn view(snapshot: &Option<Snapshot>) -> Option<ChargerView<'_>> {
    snapshot.as_ref().map(|s| ChargerView {
        state: &s.state,
        read_at_ms: s.read_at_ms,
        now_ms: now_ms(),
    })
}

/// The heap figures of the rule of design D4 at this moment.
fn heap_now() -> Heap {
    Heap {
        // The MQTT session's heap counts as free: it yields before the block is taken
        // (m2-mqtt-client D5 step 1).
        free_bytes: u32::try_from(crate::heap::free().saturating_add(mqtt::held_bytes()))
            .unwrap_or(u32::MAX),
        work_block_bytes: ota::UPDATE_HEAP_BYTES as u32,
        reserve_full_bytes: ota::HEAP_RESERVE_BYTES as u32,
        reserve_held_bytes: ota::HEAP_RESERVE_HELD_BYTES as u32,
    }
}

/// Waits at most [`PROOF_WAIT_MS`] for the proof of this upload's hold (`api::firmware_update::
/// proof`: the snapshot echoes the hold and shows a reading of the sleeping controller received
/// after it). Reads the snapshot every [`PROOF_POLL_MS`], ends early on proof, and asks core 1
/// for one reading (`STATUS_REQ`) once, when the snapshot first echoes the hold: an already
/// sleeping controller would give none before its next `$GS`, up to 5000 ms away (design A29).
/// Dropped while it waits, the `Upload` that owns the hold drops with its future: nothing is left.
async fn wait_for_proof(number: u32) -> bool {
    let started = now_ms();
    let mut asked = false;
    loop {
        if let Some(snapshot) = latest() {
            if fw::proof(&snapshot.state, number) {
                return true;
            }
            let echoed = snapshot
                .state
                .update_hold
                .is_some_and(|hold| hold.upload == number);
            if echoed && !asked {
                asked = true;
                ota::request_status();
            }
        }
        let left = PROOF_WAIT_MS.saturating_sub(now_ms().saturating_sub(started));
        if left == 0 {
            return false;
        }
        Timer::after(Duration::from_millis(left.min(PROOF_POLL_MS))).await;
    }
}

/// The request, answered. See the module doc.
pub(super) async fn serve<R: Read, W: ResponseWriter<Error = R::Error>>(
    api: Api,
    parts: RequestParts<'_>,
    mut body: RequestBodyConnection<'_, R>,
    response_writer: W,
) -> Result<ResponseSent, W::Error> {
    let mut buf = [0u8; ACCEPTED_BUF];
    let (reply, held) = match receive(api, &parts, &mut body, &mut buf).await {
        Ok(accepted) => accepted,
        Err(e) => {
            info!("ota: upload refused ({} {})", e.status(), e.code());
            (error_reply(e, &mut buf), Held::none())
        }
    };
    // Every answer of this route ends the connection (module doc); after a 202 the unit restarts.
    api.conn.close_after_response();
    let len = reply.len.min(buf.len());
    let response = Response::new(StatusCode::new(reply.status), Payload::Bytes(&buf[..len]))
        .with_content_type("application/json")
        .with_headers(assets::Headers::Api {
            retry_after_s: reply.retry_after_s,
            ui: false,
            close: true,
        });
    // Inside the bound below: `finalize` drains a body that was not read (a refusal before the
    // body) until the request deadline.
    let write = async {
        let connection = body.finalize().await?;
        response.write_to(connection, response_writer).await
    };
    let mut write = core::pin::pin!(write);
    let sent = match select(
        write.as_mut(),
        Timer::after(Duration::from_millis(ACCEPTED_WRITE_MS)),
    )
    .await
    {
        Either::First(sent) => sent,
        Either::Second(()) => {
            if held.is_token() {
                warn!(
                    "ota: the 202 is not written after {ACCEPTED_WRITE_MS} ms, restarting anyway"
                );
            }
            drop(held);
            return write.await;
        }
    };
    // Written or failed: the restart is requested now. (A closing connection's write ends in an
    // error after its flush, so the result does not tell a failed 202 from a sent one.)
    drop(held);
    sent
}

/// Admission, PIN, body and switch; the 202 rendered into `buf` with its restart token.
async fn receive<R: Read>(
    api: Api,
    parts: &RequestParts<'_>,
    body: &mut RequestBodyConnection<'_, R>,
    buf: &mut [u8],
) -> Result<(Reply, Held), ApiError> {
    let wanted = Wanted::of(parts.headers());
    let content_length = if wanted.framing_is_bad() {
        ContentLength::Malformed
    } else {
        match wanted.content_length.get(None) {
            None => ContentLength::Absent,
            Some(v) => core::str::from_utf8(v)
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
                .map_or(ContentLength::Malformed, ContentLength::Bytes),
        }
    };
    let request = fw::Request {
        method: parts.method().as_bytes(),
        path: parts.path().encoded().as_bytes(),
        query: parts.query().map_or(&b""[..], |q| q.0.as_bytes()),
        host: wanted.host.get(None),
        origin: wanted.origin.get(Some(super::NULL_ORIGIN)),
        content_type: wanted.content_type.get(Some(UNUSABLE)),
        authorization: wanted.authorization.get(Some(UNUSABLE)),
        installer_pin: wanted.installer_pin.get(Some(UNUSABLE)),
        content_length,
    };
    let mailbox = api.shared.ota;
    // The snapshot and the unit that borrows it end with this block: neither is kept across the
    // `.await`s below.
    let (check, admitted) = {
        let snapshot = latest();
        let unit = Unit {
            ota: ota::published().map(|p| p.state()),
            storage_read_only: crate::storage::read_only(),
            interface: api.interface(),
            // The held figure at admission: the least an upload can need (design D3 step 1).
            heap: heap_now(),
            charger: view(&snapshot),
            slots: &SLOTS,
            hub: api.shared.hub,
            latch: mailbox.latch(),
        };
        api.with_policy(|policy| with_auth(|a| fw::admit(policy, &request, &unit, a, now_ms())))??
    };

    let proof: UploadProof = match check {
        // The page was open at admission: an upload that began goes on (`m3-settings-by-subject`
        // D6), with no PIN to hash.
        UploadCheck::Open(proof) => proof,
        // The step-up PIN (design D2): settle, then one step of hashing with no lock held, then
        // yield.
        UploadCheck::Pin(mut check) => loop {
            let quiet = crate::reader_bus::quiet().await;
            match with_auth(|a| a.settle_pin_check(check, now_ms()))?? {
                PinCheckStep::Pending(mut pending) => {
                    pending.hash(STEP_ITERATIONS);
                    check = pending;
                }
                PinCheckStep::Matched(matched) => break matched.into(),
            }
            drop(quiet);
            yield_now().await;
        },
    };
    // Design D3 steps 3 and 4 in one synchronous step: no `.await` between the proof above
    // and `matched`, which checks the charge again on the latest snapshot and raises the hold.
    // The number is dropped with this future, however it ends: the `config` task then frees what
    // is left. `next_upload` never returns 0.
    let live = mailbox.next_upload();
    let number = live.number();
    let upload = {
        let snapshot = latest();
        admitted.matched(proof, view(&snapshot).as_ref(), number)?
    };
    // Core 1 applies the hold at once, not at its next deadline.
    CORE1_WAKE.signal(());
    let ContentLength::Bytes(length) = content_length else {
        // Not reachable: the admission took a length only.
        return Err(ApiError::LengthRequired);
    };
    let total = upload.fits(length)?;
    let target = upload.target();
    // Design D7: with the proof the held reserve, else the full one. A foreign-confirmed upload
    // took no hold: nothing to prove, the full reserve.
    let proven = !upload.foreign_confirmed() && wait_for_proof(number).await;
    let reserve = heap_now().reserve_bytes(proven) as usize;
    ota::note(
        number,
        if proven {
            "hold proven, held heap reserve"
        } else {
            "hold not proven, full heap reserve"
        },
    );
    // Design D9: after the proof wait. Dropped on every return below; moved into the switch
    // request at the end.
    let resume = mqtt_yield().await?;
    // No `.await` since the session was seen holding nothing: the safety check on the real heap.
    let block = Block::take(reserve).ok_or(ApiError::Busy)?;
    let progress = ProgressShown::new(number, total);

    let revision = esp_hal::efuse::chip_revision();
    let mut parser = ImageParser::new(
        ChipTarget {
            chip_id: CHIP_ID,
            revision_full: u16::from(revision.major) * 100 + u16::from(revision.minor),
        },
        total,
    );
    let mut reader = body.body().reader().with_different_timeout(TOTAL_TIMEOUT);
    let mut block = Some(block);
    let mut identified = false;
    let mut received = 0u32;
    let mut filled = 0usize;
    let mut offset = target.offset;
    while received < total {
        let Some(b) = block.as_mut() else {
            return Err(ApiError::StorageError);
        };
        let left = usize::try_from(total - received).unwrap_or(usize::MAX);
        let end = SECTOR.min(filled.saturating_add(left));
        let Some(room) = b.sector_mut().get_mut(filled..end) else {
            return Err(ApiError::StorageError);
        };
        let n = match with_timeout(IDLE_TIMEOUT, reader.read(room)).await {
            Ok(Ok(n)) if n > 0 => n,
            // The peer closed, stalled 10 s, or the 300 s ran out: nothing is switched.
            Ok(Ok(_)) | Ok(Err(_)) | Err(_) => {
                info!("ota: upload {number}: the body stopped at {received} of {total} B");
                return Err(ApiError::InvalidBody);
            }
        };
        let fresh = room.get(..n).unwrap_or(&[]);
        parser.feed(fresh).map_err(invalid_image)?;
        filled += n;
        received = received.saturating_add(u32::try_from(n).unwrap_or(u32::MAX));
        progress.received(received);
        // The parser knows the descriptor by byte 112 or has refused the image (nvs-map
        // proptest), so this runs before the first sector goes out at byte 4096 or at the end.
        if !identified && let Some(d) = parser.descriptor() {
            identify(d, &upload)?;
            identified = true;
        }
        if filled == SECTOR || received >= total {
            if received >= total {
                // The image's verdict before its last sector is written.
                parser.finish().map_err(invalid_image)?;
            }
            let Some(full) = block.take() else {
                return Err(ApiError::StorageError);
            };
            let len = u32::try_from(filled).unwrap_or(u32::MAX);
            let (back, result) = mailbox.sector(number, total, offset, len, full).await;
            block = back;
            result?;
            offset = offset.saturating_add(len);
            filled = 0;
        }
    }
    // The work block goes back to the heap before the switch.
    drop(block);
    // The verdict again (`finish` only reads), for its descriptor; an empty body
    // (`Content-Length: 0`) never entered the loop and gets its verdict here: `length`.
    let descriptor = parser.finish().map_err(invalid_image)?.descriptor;
    let foreign = !descriptor.is_nova();
    // The no-vehicle final check also runs for a Nova image sent with `confirm=foreign-image`:
    // that upload took no hold (design D3).
    let vehicle_check = foreign || upload.foreign_confirmed();
    let held = mailbox
        .switch(number, upload, resume, vehicle_check)
        .await?;
    drop(progress);
    let project = printable(descriptor.project());
    let version = printable(descriptor.version());
    info!("ota: upload {number} switched to {project} {version}");
    let reply = render_accepted(&project, &version, foreign, buf).map_err(|_| ApiError::Busy)?;
    Ok((reply, held))
}

/// The MQTT session gives its memory up (m2-mqtt-client D5 step 3): the token, then at most
/// [`YIELD_WAIT`] for its held bytes to be 0, looked at before any wait. Not in time: 503 `busy`,
/// and the token, dropped here, resumes MQTT. Returns with no `.await` after the last look.
async fn mqtt_yield() -> Result<ResumeToken, ApiError> {
    let resume = mqtt::request_yield().ok_or(ApiError::Busy)?;
    let deadline = Instant::now() + YIELD_WAIT;
    loop {
        if mqtt::held_bytes() == 0 {
            return Ok(resume);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.as_ticks() == 0 {
            warn!("ota: the MQTT session did not free its memory in time");
            return Err(ApiError::Busy);
        }
        Timer::after(left.min(YIELD_POLL)).await;
    }
}

/// One site for the refusal's text table: each inlined `as_str` copies it into `.data`.
#[inline(never)]
fn invalid_image(refusal: ImageRefusal) -> ApiError {
    ApiError::InvalidImage {
        reason: refusal.as_str(),
    }
}

/// The first check of a foreign image, once its descriptor is read (design D5): it needs the
/// confirmation, and no vehicle on the latest reading. Both come before any erase: the first
/// sector goes to the flash only after byte 4096, and the descriptor ends at byte 112.
fn identify(descriptor: &AppDescriptor, upload: &fw::Upload<'_>) -> Result<(), ApiError> {
    if descriptor.is_nova() {
        return Ok(());
    }
    if !upload.foreign_confirmed() {
        return Err(ApiError::ConfirmationRequired);
    }
    let reading = status_reading();
    vehicle_check(
        &reading.link_snapshot(),
        reading.health,
        now_ms(),
        reading.max_age_ms,
    )
}

/// A descriptor string for the 202: printable ASCII kept, every other byte `?` (design D2).
fn printable(field: &[u8]) -> String<32> {
    let mut out = String::new();
    for &b in field.iter().take(32) {
        let c = if (0x20..0x7F).contains(&b) {
            char::from(b)
        } else {
            '?'
        };
        // Cannot fail: at most 32 one-byte characters.
        let _ = out.push(c);
    }
    out
}
