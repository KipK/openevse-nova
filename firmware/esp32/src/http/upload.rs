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
//! then the MQTT yield below, then the memory of the update ([`Ready::take_memory`]) with the held or
//! the full reserve. A foreign upload takes no hold, waits for no proof and keeps the full reserve. The
//! whole order: PIN (protected page only), `matched`, proof wait, MQTT yield, memory.
//!
//! Bounds: the body reader's deadline is replaced by 300 s for the whole upload, and each read has
//! its own 10 s; either ends the update with 400 `invalid_body` and nothing switched. Every answer
//! closes the connection: a refusal before the body is read is written once picoserve has drained
//! it until the 5 s request deadline, one during the body at once (the client may see a reset).
//!
//! MQTT yield (change `m2-mqtt-client` task 5.6, design D5): `fw::admit` counts the heap the MQTT
//! session holds as free; after the proof wait, the upload takes the MQTT resume token and waits at
//! most 2000 ms ([`YIELD_WAIT`], 20 ms polls) for the session to hold no heap, at once when it holds
//! none, never on the `yielded` status. Held bytes not 0 in time: 503 `busy`.
//!
//! Memory: a store of the settings borrows about 21 KB of the heap for its cache while it runs. What the
//! update needs is checked and taken in one step, at once when it is there, else every 20 ms for at most
//! 1500 ms ([`HEAP_WAIT`]), then 503 `busy`. Nothing is taken from the heap for the update after that,
//! but the box of a download's handshake.
//!
//! [`admission`], [`ready`], [`Image`], [`switch`] and [`answer`] are also those of an image that the
//! charger downloads itself (`download.rs`).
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
use api::firmware_update::attempts::DOWNLOAD_MAX_MS;
use api::firmware_update::site::{Range, Version};
use api::firmware_update::{
    self as fw, ACCEPTED_BUF, ChargerView, ContentLength, Heap, Unit, UploadCheck, UploadProof,
    render_accepted, vehicle_check,
};
use api::guard::HostPolicy;
use api::installer_auth::InstallerAuth;
use api::installer_auth::PinCheckStep;
use api::pin::STEP_ITERATIONS;
use api::render::Reply;
use api::state::Snapshot;
use nvs_map::{AppDescriptor, ChipTarget, ImageParser, ImageRefusal};

use super::{Api, Args, UNUSABLE, Wanted, error_reply};
use crate::assets::{self, Payload};
use crate::auth::with_auth;
use crate::mqtt::{self, ResumeToken};
use crate::ota::{self, Block, Live, ProgressShown};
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
/// The longest wait for the MQTT session's memory (m2-mqtt-client D5 step 3), and its poll period: a
/// computation of its handshake keeps core 0 up to 1200 ms, then its socket has 200 ms to leave
/// (`m6-mqtt-tls` D6).
pub(crate) const YIELD_WAIT: Duration = Duration::from_millis(2000);
const YIELD_POLL: Duration = Duration::from_millis(20);
/// The longest wait for the heap that a store of the settings borrows, at the poll period above. On the
/// emulator a store takes 45 to 315 ms, one that collects a sector 933 ms; a board can be slower.
const HEAP_WAIT: Duration = Duration::from_millis(1500);

// An update never outlives its hold (`m6-github-update` D4b): the proof, MQTT's memory, the heap of a
// store, the bytes of a download or of an upload, about 10 s for the last flash call behind a store of
// the user and the final check, then the restart.
const _: () = assert!(DOWNLOAD_MAX_MS == TOTAL_TIMEOUT.as_millis());
const _: () = assert!(
    PROOF_WAIT_MS
        + YIELD_WAIT.as_millis()
        + HEAP_WAIT.as_millis()
        + DOWNLOAD_MAX_MS
        + 10_000
        + nvs_map::RESTART_AFTER_SWITCH_MS
        + api::reset::UNATTENDED_RESTART_WAIT_MS
        < evse_core::charger::HOLD_MAX_MS
);

#[cfg(feature = "esp32")]
const CHIP_ID: u16 = nvs_map::CHIP_ESP32;
#[cfg(feature = "esp32s3")]
const CHIP_ID: u16 = nvs_map::CHIP_ESP32S3;

pub(super) fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// The latest charger snapshot, copied (never held across an `.await`).
pub(super) fn latest() -> Option<Snapshot> {
    SNAPSHOT.lock(|s| s.get())
}

/// `snapshot` as the rule of `api::firmware_update` reads it: with the charger's clock, which is
/// this one (core 1 stamps its snapshots with the same `Instant`), not the lockout's.
pub(super) fn view(snapshot: &Option<Snapshot>) -> Option<ChargerView<'_>> {
    snapshot.as_ref().map(|s| ChargerView {
        state: &s.state,
        read_at_ms: s.read_at_ms,
        now_ms: now_ms(),
    })
}

/// The heap figures of the rule of design D4 at this moment. `download_bytes`: what an update by
/// download takes beside the work block.
fn heap_now(download_bytes: usize) -> Heap {
    Heap {
        // The MQTT session's heap counts as free: it yields before the block is taken
        // (m2-mqtt-client D5 step 1).
        free_bytes: u32::try_from(crate::heap::free().saturating_add(mqtt::held_bytes()))
            .unwrap_or(u32::MAX),
        work_block_bytes: (ota::UPDATE_HEAP_BYTES + download_bytes) as u32,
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
    (api, parts, mut body, response_writer): Args<'_, R, W>,
) -> Result<ResponseSent, W::Error> {
    let mut buf = [0u8; ACCEPTED_BUF];
    let result = receive(api, &parts, &mut body, &mut buf).await;
    answer(api, body, response_writer, UPLOAD, result, &mut buf).await
}

/// What [`answer`] says was refused, for an update.
pub(super) const UPLOAD: &str = "ota: upload";

/// Writes the end of an update: its 202, rendered in `buf`, or the refusal. Also the end of a language
/// that was asked for. `what`: for the log.
pub(super) async fn answer<R: Read, W: ResponseWriter<Error = R::Error>>(
    api: Api,
    body: RequestBodyConnection<'_, R>,
    response_writer: W,
    what: &str,
    result: Result<(Reply, Held), ApiError>,
    buf: &mut [u8],
) -> Result<ResponseSent, W::Error> {
    let (reply, held) = result.unwrap_or_else(|e| {
        info!("{what} refused ({} {})", e.status(), e.code());
        (error_reply(e, buf), Held::none())
    });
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

/// Admission, body and switch; the 202 rendered into `buf` with its restart token.
async fn receive<R: Read>(
    api: Api,
    parts: &RequestParts<'_>,
    body: &mut RequestBodyConnection<'_, R>,
    buf: &mut [u8],
) -> Result<(Reply, Held), ApiError> {
    let wanted = Wanted::of(parts.headers());
    let content_length = if wanted.framing_is_bad() {
        ContentLength::Malformed
    } else if wanted.content_length.value.is_none() {
        ContentLength::Absent
    } else {
        // The very length that picoserve reads up to: the framing is good.
        ContentLength::Bytes(body.content_length() as u64)
    };
    let request = request_of(parts, &wanted, content_length);
    let (check, admitted) = admission(api, 0, |policy, unit, auth| {
        fw::admit(policy, &request, unit, auth, now_ms())
    })?;
    let ready = ready(api, check, admitted).await?;
    let total = ready.upload.fits(body.content_length() as u64)?;
    // In a block: the image and its parser end before the switch.
    let written = {
        let mut image = None;
        ready
            .take_memory(0, &mut || {
                image = Image::new(&ready).ok();
                image.is_some()
            })
            .await?;
        let mut image = image.ok_or(ApiError::Busy)?;
        image.announce(total, &ready);
        let mut reader = body.body().reader().with_different_timeout(TOTAL_TIMEOUT);
        while !image.complete() {
            let n = match with_timeout(IDLE_TIMEOUT, reader.read(image.room()?)).await {
                Ok(Ok(n)) if n > 0 => n,
                // The peer closed, stalled 10 s, or the 300 s ran out: nothing is switched.
                Ok(Ok(_)) | Ok(Err(_)) | Err(_) => {
                    info!(
                        "ota: upload {}: the body stopped at {} of {total} B",
                        ready.live.number(),
                        image.received
                    );
                    return Err(ApiError::InvalidBody);
                }
            };
            image.got(n, &ready, None).await?;
        }
        image.written()?
    };
    switch(ready, written, buf).await
}

/// The request as `api` reads it.
pub(super) fn request_of<'a>(
    parts: &'a RequestParts<'_>,
    wanted: &Wanted<'a>,
    content_length: ContentLength,
) -> fw::Request<'a> {
    fw::Request {
        method: parts.method().as_bytes(),
        path: parts.path().encoded().as_bytes(),
        query: parts.query().map_or(&b""[..], |q| q.0.as_bytes()),
        host: wanted.host.get(None),
        origin: wanted.origin.get(Some(super::NULL_ORIGIN)),
        content_type: wanted.content_type.get(Some(UNUSABLE)),
        authorization: wanted.authorization.get(Some(UNUSABLE)),
        installer_pin: wanted.installer_pin.get(Some(UNUSABLE)),
        content_length,
    }
}

/// `admit` with the state of the unit at this moment. The snapshot that it borrows ends here, before
/// the first `.await` of the caller. `download_bytes`: see [`heap_now`].
pub(super) fn admission<T>(
    api: Api,
    download_bytes: usize,
    admit: impl FnOnce(&HostPolicy, &Unit<'static, '_>, &mut InstallerAuth) -> Result<T, ApiError>,
) -> Result<T, ApiError> {
    let snapshot = latest();
    let unit = Unit {
        ota: ota::published().map(|p| p.state()),
        storage_read_only: crate::storage::read_only(),
        interface: api.interface(),
        // The held figure at admission: the least an update can need (design D3 step 1).
        heap: heap_now(download_bytes),
        charger: view(&snapshot),
        slots: &SLOTS,
        hub: api.shared.hub,
        latch: api.shared.ota.latch(),
    };
    let admitted = api.with_policy(|policy| with_auth(|auth| admit(policy, &unit, auth)))?;
    if matches!(admitted, Err(ApiError::Busy)) && !unit.heap.allows(true) {
        let heap = unit.heap;
        ota::note_heap(
            "not admitted",
            heap.free_bytes as usize,
            (heap.work_block_bytes + heap.reserve_held_bytes) as usize,
        );
    }
    admitted
}

/// An admitted update that may write: what it holds until its end. Declared before what uses it, so
/// that the hold and MQTT's token drop last, on an error too.
pub(super) struct Ready {
    /// MQTT stays away while this lives.
    resume: ResumeToken,
    /// The hold, the update latch and the hub slot.
    pub(super) upload: fw::Upload<'static>,
    pub(super) live: Live,
    /// The heap to leave free: the held reserve if the pause is proven, else the full one.
    reserve: usize,
}

impl Ready {
    /// `take` takes the memory of the update, or nothing: [`Image::new`], and `download_bytes` more for
    /// a download. Tried again while the heap is short ([`HEAP_WAIT`]). MQTT takes nothing meanwhile.
    pub(super) async fn take_memory(
        &self,
        download_bytes: usize,
        take: &mut dyn FnMut() -> bool,
    ) -> Result<(), ApiError> {
        let needed = ota::UPDATE_HEAP_BYTES + download_bytes + self.reserve;
        let started = Instant::now();
        let mut waits = false;
        loop {
            let free = crate::heap::free();
            // The whole first: a part taken in vain could be what a store or the Wi-Fi needs just then.
            // No `.await` from this check to the end of `take`.
            if free >= needed && take() {
                return Ok(());
            }
            if started.elapsed() >= HEAP_WAIT {
                ota::note_heap("the heap stays short", free, needed);
                return Err(ApiError::Busy);
            }
            if !waits {
                ota::note_heap("waits for the heap", free, needed);
                waits = true;
            }
            Timer::after(YIELD_POLL).await;
        }
    }
}

/// The step-up PIN, the hold and its proof, then the memory of the MQTT session (module doc).
pub(super) async fn ready(
    api: Api,
    check: UploadCheck,
    admitted: fw::Held<'static>,
) -> Result<Ready, ApiError> {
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
    let live = api.shared.ota.next_upload();
    let number = live.number();
    let upload = {
        let snapshot = latest();
        admitted.matched(proof, view(&snapshot).as_ref(), number)?
    };
    // Core 1 applies the hold at once, not at its next deadline.
    CORE1_WAKE.signal(());
    // Design D7: with the proof the held reserve, else the full one. A foreign-confirmed upload
    // took no hold: nothing to prove, the full reserve.
    let proven = !upload.foreign_confirmed() && wait_for_proof(number).await;
    let reserve = heap_now(0).reserve_bytes(proven) as usize;
    ota::note(
        number,
        if proven {
            "hold proven, held heap reserve"
        } else {
            "hold not proven, full heap reserve"
        },
    );
    // Design D9: after the proof wait.
    let resume = mqtt_yield().await?;
    Ok(Ready {
        resume,
        upload,
        live,
        reserve,
    })
}

/// The image being received, one sector of it in RAM.
pub(super) struct Image {
    /// Away while the `config` task writes the sector.
    block: Option<Block>,
    announced: Option<Announced>,
    pub(super) received: u32,
    /// How much of the sector is in `block`, and its place in the flash.
    filled: usize,
    offset: u32,
    identified: bool,
}

/// What needs the size of the image.
struct Announced {
    total: u32,
    parser: ImageParser,
    progress: ProgressShown,
}

impl Image {
    /// Takes the work block, the check on the real heap included. Through [`Ready::take_memory`].
    pub(super) fn new(ready: &Ready) -> Result<Image, ApiError> {
        Ok(Image {
            block: Some(Block::take(ready.reserve).ok_or(ApiError::Busy)?),
            announced: None,
            received: 0,
            filled: 0,
            offset: ready.upload.target().offset,
            identified: false,
        })
    }

    /// The size of the image, before the first [`Self::got`].
    pub(super) fn announce(&mut self, total: u32, ready: &Ready) {
        let revision = esp_hal::efuse::chip_revision();
        let target = ChipTarget {
            chip_id: CHIP_ID,
            revision_full: u16::from(revision.major) * 100 + u16::from(revision.minor),
        };
        self.announced = Some(Announced {
            total,
            parser: ImageParser::new(target, total),
            progress: ProgressShown::new(ready.live.number(), total),
        });
    }

    pub(super) fn complete(&self) -> bool {
        self.announced
            .as_ref()
            .is_some_and(|image| self.received >= image.total)
    }

    /// Where the next bytes go: what is left of the sector, or of the image.
    fn room(&mut self) -> Result<&mut [u8], ApiError> {
        let left = self
            .announced
            .as_ref()
            .and_then(|image| usize::try_from(image.total - self.received).ok())
            .unwrap_or(SECTOR);
        let end = SECTOR.min(self.filled.saturating_add(left));
        self.block
            .as_mut()
            .and_then(|block| block.sector_mut().get_mut(self.filled..end))
            .ok_or(ApiError::StorageError)
    }

    /// What a download asks for next. It gives whole ranges to [`Self::got`], so a range starts with
    /// its sector.
    pub(super) fn next_range(&self) -> Range {
        self.announced.as_ref().map_or(Range::FIRST, |image| {
            Range::after(self.received, image.total)
        })
    }

    /// The whole sector, for a download between two ranges: the headers of the answer come there first.
    pub(super) fn sector(&mut self) -> Result<&mut [u8], ApiError> {
        self.block
            .as_mut()
            .map(|block| &mut block.sector_mut()[..])
            .ok_or(ApiError::StorageError)
    }

    /// `n` more bytes are in [`Self::room`]. They are checked, and a sector that is full, or the last
    /// one, goes to the flash. `asked`: the version that a download must find in the image.
    pub(super) async fn got(
        &mut self,
        n: usize,
        ready: &Ready,
        asked: Option<&Version>,
    ) -> Result<(), ApiError> {
        let (Some(mut block), Some(image)) = (self.block.take(), self.announced.as_mut()) else {
            return Err(ApiError::StorageError);
        };
        let end = self.filled.saturating_add(n);
        let fresh = block.sector_mut().get(self.filled..end).unwrap_or(&[]);
        image.parser.feed(fresh).map_err(invalid_image)?;
        self.filled = end;
        self.received = self
            .received
            .saturating_add(u32::try_from(n).unwrap_or(u32::MAX));
        image.progress.received(self.received);
        // The parser knows the descriptor by byte 112 or has refused the image (nvs-map
        // proptest), so this runs before the first sector goes out at byte 4096 or at the end.
        if !self.identified
            && let Some(d) = image.parser.descriptor()
        {
            if let Some(version) = asked {
                version.check_image(d.is_nova(), d.version())?;
            }
            identify(d, &ready.upload)?;
            self.identified = true;
        }
        let last = self.received >= image.total;
        if last {
            // The image's verdict before its last sector is written.
            image.parser.finish().map_err(invalid_image)?;
        } else if self.filled < SECTOR {
            self.block = Some(block);
            return Ok(());
        }
        let len = u32::try_from(self.filled).unwrap_or(u32::MAX);
        let (back, result) = ready
            .live
            .sector(image.total, self.offset, len, block)
            .await;
        self.block = back;
        result?;
        self.offset = self.offset.saturating_add(len);
        self.filled = 0;
        Ok(())
    }

    /// The verdict, once every sector is in the slot. The work block goes back to the heap.
    pub(super) fn written(self) -> Result<Written, ApiError> {
        let Some(image) = self.announced else {
            return Err(ApiError::StorageError);
        };
        // Again (`finish` only reads), for its descriptor. An empty image never came to `got` and
        // has its verdict here: `length`.
        let verified = image.parser.finish().map_err(invalid_image)?;
        Ok(Written {
            descriptor: verified.descriptor,
            progress: image.progress,
        })
    }
}

/// A whole and valid image in the slot, not switched to yet.
pub(super) struct Written {
    descriptor: AppDescriptor,
    progress: ProgressShown,
}

/// The switch, then the 202 rendered into `buf` with its restart token.
pub(super) async fn switch(
    ready: Ready,
    written: Written,
    buf: &mut [u8],
) -> Result<(Reply, Held), ApiError> {
    let Written {
        descriptor,
        progress,
    } = written;
    let foreign = !descriptor.is_nova();
    // The no-vehicle final check also runs for a Nova image sent with `confirm=foreign-image`:
    // that upload took no hold (design D3).
    let vehicle_check = foreign || ready.upload.foreign_confirmed();
    let held = ready
        .live
        .switch(ready.upload, ready.resume, vehicle_check)
        .await?;
    drop(progress);
    let project = printable(descriptor.project());
    let version = printable(descriptor.version());
    info!(
        "ota: upload {} switched to {project} {version}",
        ready.live.number()
    );
    let reply = render_accepted(&project, &version, foreign, buf).map_err(|_| ApiError::Busy)?;
    Ok((reply, held))
}

/// The MQTT session gives its memory up (m2-mqtt-client D5 step 3): the token, then at most
/// [`YIELD_WAIT`] for its held bytes to be 0, looked at before any wait. Not in time: 503 `busy`,
/// and the token, dropped here, resumes MQTT. Returns with no `.await` after the last look.
async fn mqtt_yield() -> Result<ResumeToken, ApiError> {
    let resume = mqtt::request_yield().ok_or(ApiError::Busy)?;
    if mqtt_left().await {
        Ok(resume)
    } else {
        Err(ApiError::Busy)
    }
}

/// Waits for the MQTT session to hold no memory, its token taken: `false` if not in time.
pub(super) async fn mqtt_left() -> bool {
    let deadline = Instant::now() + YIELD_WAIT;
    loop {
        if mqtt::held_bytes() == 0 {
            return true;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.as_ticks() == 0 {
            warn!("ota: the MQTT session did not free its memory in time");
            return false;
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
