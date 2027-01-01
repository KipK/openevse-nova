//! Firmware update (change `m1-ota`, design D2, D4, D6, D7; tasks 3.1 and 3.2): what the upload
//! route (`http/upload.rs`) and the `config` task share, and the `config` task's part of it.
//!
//! **Published OTA state** ([`Published`], design D4): the `Marker`'s one read-only scan at its
//! first sample (`validity.rs`) puts it on the heap for good and publishes the reference; the HTTP
//! task reads only this, never the flash. `confirmed` moves to true once, at the mark.
//!
//! **Progress** ([`progress`]): two atomics the upload writes and the state renderer reads; a
//! change is a state change for the WebSocket push (`api::ws`, under its rate limit).
//!
//! **Mailbox** ([`Mailbox`], core 0 only, on the heap like the hub): one request slot from the
//! upload to the `config` task and one reply slot back. The 4 KiB sector buffer and the 1 KiB
//! read-back buffer ([`Block`], the work block of design D4) move by value into a sector request
//! and back in its reply, tagged with the upload's number, so a late reply of an abandoned upload
//! is dropped, never taken by the next one. No `unsafe`, no shared buffer. An upload that goes
//! away (its future dropped mid-await) drops its [`Live`] number, which wakes the `config` task:
//! that task then drops the upload's requests and replies and its update, unless the switch began
//! (safety review of the glue, item 2), so an abandoned upload does not keep the work block. The
//! upload's [`Upload`] (update latch and hub slot) moves into the switch request: from then on
//! the `config` task owns the update's outcome, whatever the HTTP side does (safety review 2.8,
//! item 1).
//!
//! **The `config` task's part** ([`Updater`]). It owns the update from its first sector to the
//! restart: the sans-IO `nvs_map::OtaStepper` gives one flash call at a time, and the task runs
//! every configuration `Op` due before each of them (design D6). Each call is its own `ParkedFlash` call through
//! `RecordMap::outside` (spacing, a control turn and the core-1 hold for erases and writes; reads
//! held only), with a range assertion before it: slot calls inside the plan's range
//! (`OtaPlan::range`), switch and restore calls on the inactive `otadata` entry only. The switch:
//! - a foreign image, or any upload carrying `confirm=foreign-image` (it takes no update hold, so
//!   a Nova image sent with the flag gets the same check; `m2-ota-not-while-charging` D3), first
//!   gets the final vehicle check (design D5): a new `STATUS_REQ` number and
//!   `CORE1_WAKE` (core 1 calls `Charger::request_status_now`), then `final_vehicle_check` on the
//!   reply to a `$GS` sent after the request (core 1 tells by the link's `$GS` count, not the
//!   millisecond), within 1000 ms. If a configuration `Op` ran after the request, the check
//!   starts again with a new request (safety re-pass of 2.8), so no store sits between the
//!   reading and the erase; the whole check is capped at [`FINAL_CHECK_MAX_MS`];
//! - then `Upload::switch` (the live `storage::read_only()` and factory-reset latch checks, the
//!   move to `Switched`) and the stepper's switch calls: the inactive `otadata` sector erased, the
//!   entry written and read back, with `OTADATA_REWRITE` held **continuously** from that erase to
//!   the outcome, through the restore when a call fails;
//! - the outcome on `Switching`: `Switched` → `Switching::switched`, whose `Restart` goes back to
//!   the upload in a `reset_path::Held` (the 202 then drops it); `Restored` →
//!   `Switching::restored` (latch released) and 503 `storage_error`; `Unrestored` → `switched`,
//!   the restart requested at once, 503 `storage_error`;
//! - the stepper gives `RequestRestart` 3000 ms after the switch, unconditionally, from inside the
//!   `config` task's loop, which keeps serving configuration `Op`s until the reset.
//!
//! Cancellation: an upload abandoned before its switch drops its [`Live`] number, which wakes this
//! task; `Updater::forget_ended` then drops its update (with the block, if a sector was in flight:
//! a call always runs to its end first) and any untaken request or reply. After the switch began
//! the update runs to its outcome instead. Reboot: nothing here is kept; a partly written slot is
//! harmless while `otadata` is untouched (design D7).
//!
//! MQTT (change `m2-mqtt-client` D5, F1): every [`Block`] and boxed `Update` carries an
//! `UploadMemory` guard, so MQTT makes no attempt while any of them exists, whoever holds it; the
//! switch request carries the upload's resume token, which the update keeps from the switch's
//! start: dropped with it on a failed switch, held to the restart on a successful one.

use core::cell::Cell;
use core::mem::MaybeUninit;
use core::ops::Range;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use alloc::boxed::Box;
use alloc::vec::Vec as HeapVec;
use api::error::ApiError;
use api::firmware_update::{
    FinalCheck, OtaState, Slot, Switching, UpdateLatch, Upload, final_vehicle_check,
};
use api::mqtt::upload_yield::UploadMemory;
use api::state::FirmwareProgress;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::Instant;
use embedded_storage_async::nor_flash::{NorFlash, ReadNorFlash};
use log::{info, warn};
use nvs_map::{
    OTA_ENTRY_LEN, Op, OpKind, OtaAction, OtaLayout, OtaPlan, OtaProgress, OtaStepper,
    OutsideFlash, RESTART_AFTER_SWITCH_MS, SwitchEntry, switch_entry, switch_ops,
};

use crate::flash::ParkedFlash;
use crate::mqtt::ResumeToken;
use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::reset_path::Held;
use crate::shared::{CORE1_WAKE, STATUS_REQ, status_reading};
use crate::storage::{self, Records};
use crate::validity::Rewrite;

const SECTOR: usize = nvs_map::FLASH_SECTOR;
const CHUNK: usize = nvs_map::OTA_CHUNK as usize;
/// The lengths of an `Op` (`u32`) that the range assertions compare with.
const SECTOR_LEN: u32 = nvs_map::FLASH_SECTOR as u32;
const ENTRY_LEN: u32 = OTA_ENTRY_LEN as u32;
/// The work block of design D4: the sector buffer and the read-back buffer. The parser with its
/// SHA-256 state lives in the boxed upload future (`http/upload.rs`), which the heap rule counts
/// as already taken.
pub const WORK_BLOCK_BYTES: usize = SECTOR + CHUNK;
/// What must stay free after the work block (design D4): the read cache's hot reserve, its hot
/// lines and its slot table, so an Off's collecting store during the update keeps them.
pub const HEAP_RESERVE_BYTES: usize = storage::CACHE_HOT_RESERVE
    + nvs_map::CACHE_HOT_LINES * nvs_map::CACHE_LINE
    + nvs_map::CACHE_SLOT_TABLE_BYTES;
/// The same without the 24 hot lines: what an upload whose update hold is proven leaves free
/// (change `m2-ota-not-while-charging`, design D7, I8). The controller sleeps and no charge can
/// start, so an Off's collecting store may run with a starved cache (probe 0.2: worst 557 ms).
pub const HEAP_RESERVE_HELD_BYTES: usize =
    storage::CACHE_HOT_RESERVE + nvs_map::CACHE_SLOT_TABLE_BYTES;
// Written with the literal 24 x 512 B so that a change of the cache's constants cannot move the
// held figure along unseen: the two reserves differ by exactly the 24 hot lines.
const _: () = assert!(HEAP_RESERVE_HELD_BYTES == HEAP_RESERVE_BYTES - 24 * 512);
// The figure itself too: a larger `STATE_BUF` raises it, and each open stream lowers the free heap
// (m2-load-shedding D12). When it moves, work out again how many streams an upload still fits
// beside, then change the need in `tests/l2/test_stream_heap.py` and the figures in `api`'s tests.
const _: () = assert!(HEAP_RESERVE_HELD_BYTES == 45_208);
/// What an update takes from the heap after admission: the work block and the `config` task's
/// [`Update`]. Admission checks the D4 rule against it, then [`Block::take`] does, and takes the
/// whole in the same synchronous step: nothing is checked, or refused, after that, but the box of a
/// download's handshake.
pub const UPDATE_HEAP_BYTES: usize = WORK_BLOCK_BYTES + core::mem::size_of::<Update>();
/// How often the final check looks at the latest reading while it waits.
const CHECK_POLL_MS: u64 = 20;
/// Longest final check, restarts after an interleaved store included: past it the switch is
/// refused 409 `controller_state_unknown` (never a wait without end).
pub const FINAL_CHECK_MAX_MS: u64 = 5000;

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

// The log lines of an update go through these three functions: a `log` site costs about 130 B of
// code at opt-level "s" (the level check, the argument array, the call), so the many lines that
// differ only by a fixed text share one site each (m1-ota task 4.1). Not inlined on purpose.

/// `ota: upload <upload>: <text>` at info level.
#[inline(never)]
pub fn note(upload: u32, text: &str) {
    info!("ota: upload {upload}: {text}");
}

/// `ota: <text>, <free> B free, <needed> B needed`: an update that the heap delays or refuses.
#[inline(never)]
pub fn note_heap(text: &str, free: usize, needed: usize) {
    info!("ota: {text}, {free} B free, {needed} B needed");
}

/// `ota: upload <upload>: <text>` at warn level: a refusal or a failure.
#[inline(never)]
fn note_warn(upload: u32, text: &str) {
    warn!("ota: upload {upload}: {text}");
}

/// `ota: upload <upload>: <text> (<code>)` at info level: a refusal with its error code.
#[inline(never)]
fn note_refused(upload: u32, text: &str, e: &ApiError) {
    info!("ota: upload {upload}: {text} ({})", e.code());
}

// ---- published OTA state (design D4) ------------------------------------------------------

/// What the `Marker` found at its first sample. On the heap for the life of the firmware.
pub struct Published {
    flash_capacity: u32,
    confirmed: AtomicBool,
    /// `Standing::last_update_failed`: the state warning `last_update_failed`.
    last_update_failed: bool,
    /// The layout and the running slot's flash offset, for the `config` task's plan and switch;
    /// `None` on a unit that is not an OTA unit, or (`running`) that runs from no OTA slot.
    layout: Option<OtaLayout>,
    running: Option<u32>,
}

impl Published {
    /// `running`: the flash offset of the running image, when it is one of `layout`'s slots.
    pub fn new(
        layout: Option<OtaLayout>,
        running: Option<u32>,
        flash_capacity: u32,
        confirmed: bool,
        last_update_failed: bool,
    ) -> Self {
        Published {
            flash_capacity,
            confirmed: AtomicBool::new(confirmed),
            last_update_failed,
            layout,
            running,
        }
    }

    /// The slot an update writes, with its index: exactly two OTA slots, one of them running, the
    /// other one.
    fn target(&self) -> Option<(usize, Slot)> {
        let layout = self.layout.filter(|l| l.slot_count() == 2)?;
        let running = layout.slot_index_at(self.running?)?;
        let index = 1 - running.min(1);
        let (offset, size) = layout.slot(index)?;
        Some((index, Slot { offset, size }))
    }

    /// The admission's view (`api::firmware_update::admit`).
    pub fn state(&self) -> OtaState {
        OtaState {
            target: self.target().map(|(_, slot)| slot),
            flash_capacity: self.flash_capacity,
            confirmed: self.confirmed.load(Ordering::Acquire),
        }
    }
}

static PUBLISHED: Mutex<CS, Cell<Option<&'static Published>>> = Mutex::new(Cell::new(None));

pub fn published() -> Option<&'static Published> {
    PUBLISHED.lock(|p| p.get())
}

/// The `Marker`'s first sample (once).
pub fn publish(published: &'static Published) {
    PUBLISHED.lock(|p| p.set(Some(published)));
}

/// The running image was marked valid (design D9): updates are admitted from now on.
pub fn mark_confirmed() {
    if let Some(p) = published() {
        p.confirmed.store(true, Ordering::Release);
    }
}

/// The state warning `last_update_failed` (design D7 "After a rollback").
pub fn last_update_failed() -> bool {
    published().is_some_and(|p| p.last_update_failed)
}

// ---- progress (design D2) -------------------------------------------------------------------

static RECEIVED: AtomicU32 = AtomicU32::new(0);
/// 0: no update runs.
static TOTAL: AtomicU32 = AtomicU32::new(0);
/// The upload whose progress [`TOTAL`] shows.
static SHOWN: AtomicU32 = AtomicU32::new(0);

/// `firmware_update` of the state document.
pub fn progress() -> Option<FirmwareProgress> {
    let total_bytes = TOTAL.load(Ordering::Acquire);
    (total_bytes != 0).then(|| FirmwareProgress {
        received_bytes: RECEIVED.load(Ordering::Acquire),
        total_bytes,
    })
}

/// Shows an update's progress while it lives (every exit of the upload drops it).
pub struct ProgressShown {
    upload: u32,
}

impl ProgressShown {
    pub fn new(upload: u32, total_bytes: u32) -> Self {
        SHOWN.store(upload, Ordering::Release);
        RECEIVED.store(0, Ordering::Release);
        TOTAL.store(total_bytes, Ordering::Release);
        ProgressShown { upload }
    }

    pub fn received(&self, bytes: u32) {
        RECEIVED.store(bytes, Ordering::Release);
    }
}

impl Drop for ProgressShown {
    fn drop(&mut self) {
        // Only its own: a restored switch frees the latch before its upload reads the reply, so
        // a newer upload may already show its progress.
        if SHOWN.load(Ordering::Acquire) == self.upload {
            TOTAL.store(0, Ordering::Release);
        }
    }
}

// ---- the mailbox ----------------------------------------------------------------------------

/// The work block: the sector being written and the read-back buffer (design D4, D6). Its owner
/// is the upload while it reads, the `config` task while the sector's calls run.
pub struct Block {
    sector: HeapVec<u8>,
    readback: HeapVec<u8>,
    /// The memory of the [`Update`], which the first sector brings to the `config` task's [`start`].
    /// Not taken there: a store, or two frames of the Wi-Fi in the heap at that moment, would refuse
    /// the update.
    update: Option<Box<MaybeUninit<Update>>>,
    /// Keeps MQTT down while the block exists, whoever holds it (m2-mqtt-client D5, F1, I9).
    _counted: UploadMemory<'static>,
}

impl Block {
    /// The whole of [`UPDATE_HEAP_BYTES`], or `None` when the heap cannot give it with `reserve`
    /// still free after it (design D4). Checked here, not only at admission: the PIN loop and the
    /// proof wait between them yield to every other core-0 task.
    pub fn take(reserve: usize) -> Option<Block> {
        if crate::heap::free().saturating_sub(UPDATE_HEAP_BYTES) < reserve {
            return None;
        }
        Some(Block {
            sector: crate::http::try_buffer(SECTOR)?,
            readback: crate::http::try_buffer(CHUNK)?,
            update: Some(crate::http::try_box_with((), |()| MaybeUninit::uninit()).ok()?),
            // Last: counted only once the rest is taken, in the same synchronous step.
            _counted: crate::mqtt::upload_memory(),
        })
    }

    /// The sector buffer (4096 B) the upload fills.
    pub fn sector_mut(&mut self) -> &mut [u8] {
        &mut self.sector
    }
}

/// Upload → `config` task.
pub enum ToConfig {
    /// `block.sector[..len]` goes to the target slot at flash offset `offset`. The first sector of
    /// a new upload number starts its plan (`total_bytes` of image).
    Sector {
        upload: u32,
        total_bytes: u32,
        offset: u32,
        len: u32,
        block: Block,
    },
    /// Every sector is written and read back and the image passed its checks: switch. The MQTT
    /// resume token travels with the admitted upload: the `config` task drops it on a failed
    /// switch, a successful one restarts the unit with it held (m2-mqtt-client D5).
    Switch {
        upload: u32,
        admitted: Upload<'static>,
        resume: ResumeToken,
        /// The final no-vehicle check runs first: the image is foreign, or the upload carried
        /// `confirm=foreign-image` whatever the image is (change `m2-ota-not-while-charging`,
        /// design D3: such an upload takes no hold, so it never restarts into a charge).
        vehicle_check: bool,
    },
}

/// `config` task → upload.
pub enum ToHttp {
    Sector {
        upload: u32,
        block: Option<Block>,
        result: Result<(), ApiError>,
    },
    Switch {
        upload: u32,
        result: Result<Held, ApiError>,
    },
}

impl ToConfig {
    fn upload(&self) -> u32 {
        match self {
            ToConfig::Sector { upload, .. } | ToConfig::Switch { upload, .. } => *upload,
        }
    }
}

impl ToHttp {
    fn upload(&self) -> u32 {
        match self {
            ToHttp::Sector { upload, .. } | ToHttp::Switch { upload, .. } => *upload,
        }
    }
}

/// See the module doc. Core 0 only (the upload and the `config` task share its executor).
pub struct Mailbox {
    to_config: Channel<NoopRawMutex, ToConfig, 1>,
    to_http: Channel<NoopRawMutex, ToHttp, 1>,
    uploads: Cell<u32>,
    /// The last upload number whose [`Live`] was dropped.
    ended: Cell<u32>,
    latch: UpdateLatch,
}

/// An upload's number, live until dropped (module doc).
pub struct Live {
    mailbox: &'static Mailbox,
    number: u32,
}

impl Live {
    pub fn number(&self) -> u32 {
        self.number
    }

    /// The next sector, written and read back; the block comes back either way, unless
    /// the `config` task lost it (then `None` and an error).
    pub async fn sector(
        &self,
        total_bytes: u32,
        offset: u32,
        len: u32,
        block: Block,
    ) -> (Option<Block>, Result<(), ApiError>) {
        let request = ToConfig::Sector {
            upload: self.number,
            total_bytes,
            offset,
            len,
            block,
        };
        match self.mailbox.ask(request).await {
            ToHttp::Sector { block, result, .. } => (block, result),
            ToHttp::Switch { .. } => (None, Err(ApiError::StorageError)),
        }
    }

    /// The switch, run by the `config` task to its outcome (module doc).
    pub async fn switch(
        &self,
        admitted: Upload<'static>,
        resume: ResumeToken,
        vehicle_check: bool,
    ) -> Result<Held, ApiError> {
        let request = ToConfig::Switch {
            upload: self.number,
            admitted,
            resume,
            vehicle_check,
        };
        match self.mailbox.ask(request).await {
            ToHttp::Switch { result, .. } => result,
            ToHttp::Sector { .. } => Err(ApiError::StorageError),
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.mailbox.ended.set(self.number);
        crate::config_task::CONFIG_WAKE.signal(());
    }
}

/// The mailbox, on the heap for the life of the firmware. Call once, at boot.
pub fn init() -> &'static Mailbox {
    Box::leak(Box::new(Mailbox {
        to_config: Channel::new(),
        to_http: Channel::new(),
        uploads: Cell::new(0),
        ended: Cell::new(0),
        latch: UpdateLatch::new(),
    }))
}

impl Mailbox {
    pub fn latch(&'static self) -> &'static UpdateLatch {
        &self.latch
    }

    /// A number for a new upload, live until dropped.
    pub fn next_upload(&'static self) -> Live {
        // Never 0: 0 means "no hold" to core 1 and "no upload" to the hold cell (design D2).
        let number = self.uploads.get().wrapping_add(1).max(1);
        self.uploads.set(number);
        Live {
            mailbox: self,
            number,
        }
    }

    /// Whether `upload` may still be served: the latest number (the latch admits one upload at a
    /// time, so any older one went away) and not dropped yet.
    fn live(&self, upload: u32) -> bool {
        upload == self.uploads.get() && upload != self.ended.get()
    }

    /// Sends `request` and waits for the reply to its upload.
    async fn ask(&self, request: ToConfig) -> ToHttp {
        let upload = request.upload();
        self.to_config.send(request).await;
        loop {
            let reply = self.to_http.receive().await;
            if reply.upload() == upload {
                return reply;
            }
            // Dropped here: a block goes back to the heap, a restart token requests its restart
            // (it can only be that of a switch whose upload went away: the restart is due).
            note(reply.upload(), "a late reply dropped");
        }
    }

    /// `config` task: the next request.
    pub async fn request(&self) -> ToConfig {
        self.to_config.receive().await
    }

    /// `config` task: one reply per request. A reply nobody took (its upload went away) is
    /// dropped first, so this never waits.
    fn reply(&self, reply: ToHttp) {
        while let Ok(stale) = self.to_http.try_receive() {
            note(stale.upload(), "an untaken reply dropped");
        }
        // Cannot fail: the slot was just emptied, and only this task sends.
        let _ = self.to_http.try_send(reply);
    }
}

// ---- the `config` task's part ---------------------------------------------------------------

/// What the `config` task runs next for the update (see [`Updater::next`]).
pub enum Next {
    /// Run [`Updater::call`], then ask again.
    Call,
    /// Nothing to run before this time (or a new request, a snapshot, a config deadline).
    Idle(Option<u64>),
}

enum SwitchPhase {
    None,
    /// A foreign image's final vehicle check (module doc).
    Checking {
        admitted: Upload<'static>,
        entry: SwitchEntry,
        started_at_ms: u64,
        requested_at_ms: u64,
        /// The `STATUS_REQ` number of the last request: only a reading that answers it counts.
        request: u32,
        ops_seen: u32,
    },
    /// The switch's calls run; `switching` is taken by the outcome.
    Running {
        switching: Option<Switching<'static>>,
        entry: SwitchEntry,
    },
}

struct Update {
    upload: u32,
    layout: OtaLayout,
    target_index: usize,
    /// `OtaPlan::range`: every slot call must lie inside it.
    range: Range<u32>,
    stepper: OtaStepper,
    /// The block of the sector in flight, and its flash offset.
    block: Option<Block>,
    sector_at: u32,
    /// The call `next` gave, run by `call`.
    pending: Option<OtaAction>,
    switch: SwitchPhase,
    /// `OTADATA_REWRITE`, from the switch's first erase to its outcome.
    hold: Option<Rewrite>,
    /// The MQTT resume token, from the switch's start: dropped with the update when the switch
    /// fails, held to the restart when it succeeds (m2-mqtt-client D5).
    resume: Option<ResumeToken>,
    /// Keeps MQTT down while the update exists (m2-mqtt-client D5, F1, I9).
    _counted: UploadMemory<'static>,
}

/// The `config` task's update, if any (module doc). Owned by that task.
pub struct Updater {
    mailbox: &'static Mailbox,
    update: Option<Box<Update>>,
}

enum Check {
    Wait(u64),
    Clear,
    Refused(ApiError),
}

/// Asks core 1 for a `$GS` now; returns the request's number (`shared::STATUS_REQ`).
pub fn request_status() -> u32 {
    let request = STATUS_REQ.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    CORE1_WAKE.signal(());
    request
}

type Flash<'a> = OutsideFlash<'a, ParkedFlash>;

impl Updater {
    pub fn new(mailbox: &'static Mailbox) -> Self {
        Updater {
            mailbox,
            update: None,
        }
    }

    pub fn mailbox(&self) -> &'static Mailbox {
        self.mailbox
    }

    /// What an upload that went away left behind (module doc): its update unless the switch began
    /// (the switch runs to its outcome, which owns the latch), and an untaken reply. A dropped
    /// switch reply drops its restart token, which requests the restart that is due.
    fn forget_ended(&mut self) {
        let mailbox = self.mailbox;
        if let Some(u) = self
            .update
            .take_if(|u| !u.switch_begun() && !mailbox.live(u.upload))
        {
            note(u.upload, "went away, its update dropped");
        }
        if let Ok(reply) = mailbox.to_http.try_receive() {
            if mailbox.live(reply.upload()) {
                // Cannot fail: the slot was just emptied, and only this task sends.
                let _ = mailbox.to_http.try_send(reply);
            } else {
                note(reply.upload(), "a reply that went away dropped");
            }
        }
    }

    /// A request of the upload.
    pub async fn take(&mut self, request: ToConfig, map: &mut Option<Records>) {
        if !self.mailbox.live(request.upload()) {
            // Dropped here: a block goes back to the heap, an `Upload` releases the latch.
            note(request.upload(), "a request that went away dropped");
            return;
        }
        match request {
            ToConfig::Sector {
                upload,
                total_bytes,
                offset,
                len,
                block,
            } => {
                let result = self.feed(upload, total_bytes, offset, len, block);
                if let Err((block, e)) = result {
                    self.mailbox.reply(ToHttp::Sector {
                        upload,
                        block: Some(block),
                        result: Err(e),
                    });
                }
            }
            ToConfig::Switch {
                upload,
                admitted,
                resume,
                vehicle_check,
            } => {
                if let Err(e) = self
                    .prepare_switch(upload, admitted, resume, vehicle_check, map)
                    .await
                {
                    self.mailbox.reply(ToHttp::Switch {
                        upload,
                        result: Err(e),
                    });
                }
            }
        }
    }

    /// The next sector: accepted by the stepper or given back with the error.
    fn feed(
        &mut self,
        upload: u32,
        total_bytes: u32,
        offset: u32,
        len: u32,
        mut block: Block,
    ) -> Result<(), (Block, ApiError)> {
        let current = self.update.as_ref().map(|u| (u.upload, u.switch_begun()));
        match current {
            Some((n, _)) if n == upload => {}
            // An update whose switch began owns the latch until its outcome: no new upload can
            // have been admitted.
            Some((_, true)) => return Err((block, ApiError::UpdateInProgress)),
            _ => {
                // The previous update (no switch begun) goes first.
                self.update = None;
                match start(upload, total_bytes, &mut block.update) {
                    Ok(update) => self.update = Some(update),
                    Err(e) => return Err((block, e)),
                }
            }
        }
        let Some(u) = self.update.as_mut() else {
            return Err((block, ApiError::StorageError));
        };
        if u.block.is_some() || u.stepper.feed(offset, len).is_err() {
            warn!("ota: upload {upload}: sector at {offset:#x} ({len} B) refused by the plan");
            return Err((block, ApiError::StorageError));
        }
        // The last chunk of a short sector is written word-rounded: its padding is erased flash.
        if let Some(tail) = usize::try_from(len)
            .ok()
            .and_then(|l| block.sector.get_mut(l..))
        {
            tail.fill(0xFF);
        }
        u.block = Some(block);
        u.sector_at = offset;
        Ok(())
    }

    /// A refusal drops `resume` here, before the switch begins: MQTT resumes once the update is
    /// gone too.
    async fn prepare_switch(
        &mut self,
        upload: u32,
        admitted: Upload<'static>,
        resume: ResumeToken,
        vehicle_check: bool,
        map: &mut Option<Records>,
    ) -> Result<(), ApiError> {
        let Some(u) = self
            .update
            .as_mut()
            .filter(|u| u.upload == upload && u.stepper.is_written() && !u.switch_begun())
        else {
            return Err(ApiError::StorageError);
        };
        let map = map.as_mut().ok_or(ApiError::OtaUnavailable)?;
        let mut flash = map.outside();
        let mut entries = [[0u8; OTA_ENTRY_LEN]; 2];
        for (sector, entry) in entries.iter_mut().enumerate() {
            if let Err(e) = flash.read(u.layout.entry_offset(sector), entry).await {
                warn!("ota: otadata read failed before the switch: {e:?}");
                return Err(ApiError::StorageError);
            }
        }
        let entry = switch_entry(&entries, u.layout.slot_count(), u.target_index)
            .ok_or(ApiError::StorageError)?;
        // From here every refusal drops the update, and the token with it.
        u.resume = Some(resume);
        info!(
            "ota: upload {upload} written and verified ({}), switching to ota_{} (otadata sector {})",
            if vehicle_check {
                "no-vehicle check first"
            } else {
                "held Nova image"
            },
            u.target_index,
            entry.sector
        );
        if vehicle_check {
            let now = now_ms();
            let request = request_status();
            u.switch = SwitchPhase::Checking {
                admitted,
                entry,
                started_at_ms: now,
                requested_at_ms: now,
                request,
                ops_seen: crate::config_task::ops_run(),
            };
            return Ok(());
        }
        self.begin_switch(admitted, entry);
        Ok(())
    }

    /// `Upload::switch` and the stepper's switch calls (module doc); every refusal is answered.
    fn begin_switch(&mut self, admitted: Upload<'static>, entry: SwitchEntry) {
        let Some(u) = self.update.as_mut() else {
            return;
        };
        let upload = u.upload;
        // The sequence of the entry about to be written: from the switch on, the hand-over note of
        // a held upload names it, and the boot that reads the note must come from that very entry.
        let [b0, b1, b2, b3, ..] = entry.bytes;
        let seq = u32::from_le_bytes([b0, b1, b2, b3]);
        let refused = match admitted.switch(storage::read_only(), seq) {
            Err(e) => Some(e),
            Ok(switching) => {
                // Before the first `otadata` erase: a note that names the running entry must not
                // outlive the switch (`m2-pause-across-restart` D5).
                crate::handover_note::clear();
                info!("ota: upload {upload}: switching, otadata sequence {seq}");
                let ops = switch_ops(&u.layout, entry.sector, ENTRY_LEN);
                if u.stepper.begin_switch(ops).is_err() {
                    // Nothing was erased: `otadata` is as before.
                    switching.restored();
                    Some(ApiError::StorageError)
                } else {
                    u.switch = SwitchPhase::Running {
                        switching: Some(switching),
                        entry,
                    };
                    None
                }
            }
        };
        if let Some(e) = refused {
            note_refused(upload, "switch refused", &e);
            self.update = None;
            self.mailbox.reply(ToHttp::Switch {
                upload,
                result: Err(e),
            });
        }
    }

    /// What to run next (module doc). The caller has just run every configuration `Op` due (its
    /// `write_due`) and starts the call with no `.await` before it, so the stepper is never told
    /// that one is due: none can come in between (design D6).
    pub fn next(&mut self, now: u64) -> Next {
        self.forget_ended();
        let Some(u) = self.update.as_mut() else {
            return Next::Idle(None);
        };
        if matches!(u.switch, SwitchPhase::Checking { .. }) {
            match u.check(now) {
                Check::Wait(at) => return Next::Idle(Some(at)),
                Check::Refused(e) => {
                    let upload = u.upload;
                    note_refused(upload, "final vehicle check refused", &e);
                    // Drops the `Upload`: the latch and the hub slot are released.
                    self.update = None;
                    self.mailbox.reply(ToHttp::Switch {
                        upload,
                        result: Err(e),
                    });
                    return Next::Idle(None);
                }
                Check::Clear => {
                    let SwitchPhase::Checking {
                        admitted, entry, ..
                    } = core::mem::replace(&mut u.switch, SwitchPhase::None)
                    else {
                        return Next::Idle(None);
                    };
                    note(u.upload, "final vehicle check clear, switching");
                    self.begin_switch(admitted, entry);
                }
            }
        }
        let Some(u) = self.update.as_mut() else {
            return Next::Idle(None);
        };
        loop {
            match u.stepper.next(now, false) {
                // Not given: no configuration `Op` is ever reported due (see above).
                OtaAction::Config => return Next::Idle(None),
                OtaAction::RequestRestart => {
                    info!("ota: {RESTART_AFTER_SWITCH_MS} ms after the switch, restart requested");
                    crate::restart::request();
                }
                OtaAction::Idle { wake_at_ms } => return Next::Idle(wake_at_ms),
                action => {
                    u.pending = Some(action);
                    return Next::Call;
                }
            }
        }
    }

    /// Runs the call [`Updater::next`] gave and reports it (module doc).
    pub async fn call(&mut self, map: &mut Option<Records>) {
        let Some(u) = self.update.as_mut() else {
            return;
        };
        let Some(action) = u.pending.take() else {
            return;
        };
        if matches!(action, OtaAction::Switch(_)) && u.hold.is_none() {
            // Held from the first `otadata` erase to the outcome (module doc).
            u.hold = Some(Rewrite::begin());
        }
        #[cfg(feature = "test-hooks")]
        let label = call_class(&action);
        // Test images: the `ota-fail` hook fails this call without running it.
        #[cfg(feature = "test-hooks")]
        let failed_by_hook = crate::hooks::take_ota_fail(label);
        #[cfg(not(feature = "test-hooks"))]
        let failed_by_hook = false;
        let ok = !failed_by_hook
            && match map.as_mut() {
                None => false,
                Some(map) => u.run(&mut map.outside(), action).await,
            };
        #[cfg(feature = "test-hooks")]
        crate::hooks::after_ota_call(label, ok).await;
        let progress = u.stepper.done(now_ms(), ok);
        self.report(progress);
    }

    fn report(&mut self, progress: Result<OtaProgress, nvs_map::OtaStepError>) {
        let Some(u) = self.update.as_mut() else {
            return;
        };
        let upload = u.upload;
        let storage_error = |upload| ToHttp::Switch {
            upload,
            result: Err(ApiError::StorageError),
        };
        // One reply, sent below: a reply site per arm would cost a copy of the `ToHttp` each.
        let reply = match progress {
            Ok(OtaProgress::Continue | OtaProgress::Restoring) => return,
            Ok(OtaProgress::SectorDone) => ToHttp::Sector {
                upload,
                block: u.block.take(),
                result: Ok(()),
            },
            Ok(OtaProgress::Switched) => {
                u.hold = None;
                let Some(switching) = u.take_switching() else {
                    return;
                };
                info!(
                    "ota: upload {upload}: switched, otadata read back; restart within {RESTART_AFTER_SWITCH_MS} ms"
                );
                ToHttp::Switch {
                    upload,
                    result: Ok(Held::restart(switching.switched())),
                }
            }
            Ok(OtaProgress::Restored) => {
                note_warn(
                    upload,
                    "a switch call failed, otadata restored, nothing switched",
                );
                if let Some(switching) = u.take_switching() {
                    switching.restored();
                }
                self.update = None;
                storage_error(upload)
            }
            Ok(OtaProgress::Unrestored) => {
                note_warn(
                    upload,
                    "a switch call and its restore failed, treated as switched: restart now",
                );
                u.hold = None;
                if let Some(switching) = u.take_switching() {
                    // Dropped at once: the restart is requested now (design D7).
                    drop(Held::restart(switching.switched()));
                }
                storage_error(upload)
            }
            // Not reachable during a switch (a failed switch call restores); if it were, the state
            // of `otadata` would be unknown: handled as `Unrestored`, the restart at once.
            Ok(OtaProgress::Failed) | Err(_) if u.switch_begun() => {
                note_warn(upload, "the switch lost its stepper, restart now");
                u.hold = None;
                match u.take_switching() {
                    Some(switching) => drop(Held::restart(switching.switched())),
                    None => crate::restart::request(),
                }
                storage_error(upload)
            }
            Ok(OtaProgress::Failed) | Err(_) => {
                note_warn(upload, "a slot call failed, update ended, nothing switched");
                let block = u.block.take();
                self.update = None;
                ToHttp::Sector {
                    upload,
                    block,
                    result: Err(ApiError::StorageError),
                }
            }
        };
        self.mailbox.reply(reply);
    }
}

/// Test images: the class of a flash call, for the `ota-reset` hook's log line.
#[cfg(feature = "test-hooks")]
fn call_class(action: &OtaAction) -> &'static str {
    match action {
        OtaAction::Slot(op) => match op.kind {
            OpKind::Erase => "slot-erase",
            OpKind::Write => "slot-write",
            OpKind::ReadBack => "slot-readback",
        },
        OtaAction::Switch(op) => match op.kind {
            OpKind::Erase => "otadata-erase",
            OpKind::Write => "otadata-write",
            OpKind::ReadBack => "otadata-readback",
        },
        OtaAction::Restore(op) => match op.kind {
            OpKind::Erase => "restore-erase",
            OpKind::Write => "restore-write",
            OpKind::ReadBack => "restore-readback",
        },
        _ => "other",
    }
}

/// A new update's plan, from the published layout, in `memory` ([`Block::take`]).
fn start(
    upload: u32,
    total_bytes: u32,
    memory: &mut Option<Box<MaybeUninit<Update>>>,
) -> Result<Box<Update>, ApiError> {
    let p = published().ok_or(ApiError::OtaUnavailable)?;
    let (Some(layout), Some(running_at), Some((target_index, _))) =
        (p.layout, p.running, p.target())
    else {
        return Err(ApiError::OtaUnavailable);
    };
    let plan = OtaPlan::new(&layout, target_index, running_at, total_bytes).map_err(|e| {
        warn!("ota: upload {upload}: no plan for {total_bytes} B: {e:?}");
        ApiError::StorageError
    })?;
    info!(
        "ota: upload {upload}: {total_bytes} B into ota_{target_index}, {} sectors at {:#x}",
        plan.sectors(),
        plan.range().start
    );
    // Gone with the first sector: a later one without its update is none of ours.
    let memory = memory.take().ok_or(ApiError::StorageError)?;
    let update = Update {
        upload,
        layout,
        target_index,
        range: plan.range(),
        stepper: OtaStepper::new(plan),
        block: None,
        sector_at: 0,
        pending: None,
        switch: SwitchPhase::None,
        hold: None,
        resume: None,
        _counted: crate::mqtt::upload_memory(),
    };
    Ok(Box::write(memory, update))
}

impl Update {
    fn switch_begun(&self) -> bool {
        !matches!(self.switch, SwitchPhase::None)
    }

    fn take_switching(&mut self) -> Option<Switching<'static>> {
        match &mut self.switch {
            SwitchPhase::Running { switching, .. } => switching.take(),
            _ => None,
        }
    }

    /// The final vehicle check, one look (module doc).
    fn check(&mut self, now: u64) -> Check {
        let SwitchPhase::Checking {
            started_at_ms,
            requested_at_ms,
            request,
            ops_seen,
            ..
        } = &mut self.switch
        else {
            return Check::Refused(ApiError::StorageError);
        };
        if now.saturating_sub(*started_at_ms) > FINAL_CHECK_MAX_MS {
            return Check::Refused(ApiError::ControllerStateUnknown);
        }
        let ops = crate::config_task::ops_run();
        if ops != *ops_seen {
            // A store ran after the request: its reading may predate it. Ask again.
            info!("ota: a configuration store ran during the final check, asking again");
            *ops_seen = ops;
            *requested_at_ms = now;
            *request = request_status();
            return Check::Wait(now.saturating_add(CHECK_POLL_MS));
        }
        let reading = status_reading();
        let mut link = reading.link_snapshot();
        if reading.answered != *request {
            // No reply to a `$GS` sent after this request yet, whatever the send times say.
            link.status_sent_at_ms = None;
        }
        match final_vehicle_check(
            &link,
            reading.health,
            now,
            *requested_at_ms,
            reading.max_age_ms,
        ) {
            Ok(FinalCheck::Clear) => Check::Clear,
            Ok(FinalCheck::Waiting) => Check::Wait(now.saturating_add(CHECK_POLL_MS)),
            Err(e) => Check::Refused(e),
        }
    }

    /// The flash slice of the block that `op` covers.
    fn block_range(&self, op: Op) -> Option<Range<usize>> {
        let start = usize::try_from(op.offset.checked_sub(self.sector_at)?).ok()?;
        let end = start.checked_add(usize::try_from(op.len).ok()?)?;
        (end <= SECTOR).then_some(start..end)
    }

    /// One call of the stepper, after its range assertion (design D6 "Invariant"): a slot call
    /// inside the plan's range and on the sector whose block is here (the erase is that sector's,
    /// a write or a read-back a span of its buffer); a switch or restore call on the inactive
    /// `otadata` entry only, a restore never writing.
    async fn run(&mut self, flash: &mut Flash<'_>, action: OtaAction) -> bool {
        const ERASED: [u8; OTA_ENTRY_LEN] = [0xFF; OTA_ENTRY_LEN];
        let mut back = [0u8; OTA_ENTRY_LEN];
        let (op, data, back): (Op, &[u8], &mut [u8]) = match action {
            OtaAction::Slot(op) => {
                let inside = op
                    .offset
                    .checked_add(op.len)
                    .is_some_and(|end| self.range.start <= op.offset && end <= self.range.end);
                let span = match op.kind {
                    OpKind::Erase => {
                        (op.offset == self.sector_at && op.len == SECTOR_LEN).then_some(0..0)
                    }
                    _ => self.block_range(op),
                };
                // Test images: the "Read-back mismatch" hook flips a byte of the buffer after its write.
                #[cfg(feature = "test-hooks")]
                if op.kind == OpKind::ReadBack && crate::hooks::take_ota_flip() {
                    let flipped = span
                        .as_ref()
                        .and_then(|s| self.block.as_mut()?.sector.get_mut(s.start));
                    if let Some(byte) = flipped {
                        *byte ^= 0xFF;
                        warn!("hooks: a byte of the sector buffer flipped before its read-back");
                    }
                }
                let (Some(span), Some(block), true) = (span, self.block.as_mut(), inside) else {
                    warn!("ota: slot call {op:?} outside the plan or its sector, refused");
                    return false;
                };
                let (Some(data), Some(back)) = (
                    block.sector.get(span.clone()),
                    block.readback.get_mut(..span.len()),
                ) else {
                    return false;
                };
                (op, data, back)
            }
            OtaAction::Switch(op) | OtaAction::Restore(op) => {
                let restore = matches!(action, OtaAction::Restore(_));
                let SwitchPhase::Running { entry, .. } = &self.switch else {
                    return false;
                };
                let on_entry = op.offset == self.layout.entry_offset(entry.sector)
                    && match op.kind {
                        OpKind::Erase => op.len == SECTOR_LEN,
                        OpKind::Write => !restore && op.len == ENTRY_LEN,
                        OpKind::ReadBack => op.len == ENTRY_LEN,
                    };
                if !on_entry {
                    warn!("ota: switch call {op:?} not on the inactive otadata entry, refused");
                    return false;
                }
                let data: &[u8] = if restore { &ERASED } else { &entry.bytes };
                (op, data, &mut back[..])
            }
            _ => return false,
        };
        let ok = flash_call(flash, op, data, back).await;
        #[cfg(feature = "test-hooks")]
        if ok && matches!(action, OtaAction::Switch(_)) && op.kind == OpKind::Erase {
            crate::hooks::after_switch_erase().await;
        }
        ok
    }
}

/// One flash call through the parked flash: a read-back is good only if it equals `data`. The
/// one place each `ParkedFlash` call is awaited for an update.
async fn flash_call(flash: &mut Flash<'_>, op: Op, data: &[u8], back: &mut [u8]) -> bool {
    match op.kind {
        OpKind::Erase => match op.offset.checked_add(op.len) {
            Some(end) => flash.erase(op.offset, end).await.is_ok(),
            None => false,
        },
        OpKind::Write => flash.write(op.offset, data).await.is_ok(),
        OpKind::ReadBack => flash.read(op.offset, back).await.is_ok() && *back == *data,
    }
}
