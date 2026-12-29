//! `ParkedFlash`: the one `FlashStorage`, behind the async NOR flash interface the record map
//! needs, with the parking rules of design D7 (safety review 0.2: sound).
//!
//! For each write or erase call:
//! 1. at least [`SPACING`] after the previous operation ended;
//! 2. `CORE1_WAKE` is raised and the call waits up to [`TURN_WAIT`] for `CORE1_ALIVE` to move
//!    (one completed control turn); after that it goes on, a hung core 1 is the watchdog's job;
//! 3. the data is copied into a static word-aligned [`CHUNK`]-byte buffer, so esp-storage never
//!    uses its 4 KiB stack copy; a larger write is split into chunks, each with its own turn
//!    wait and hold (the spacing is per call); an erase is split per sector the same way. No
//!    transfer with the badge reader runs meanwhile (`reader_bus`, a bounded wait);
//! 4. the esp-storage call runs on core 0 inside `critical_section::with`, with core 1 held in
//!    its IRAM spin ([`crate::hold`]) when it runs, and **nothing else in that closure**: no log,
//!    allocation, channel or `Signal`.
//!
//! Reads (step 4 only, no spacing or turn wait) are split in chunks of at most [`CHUNK`] bytes so
//! each hold stays short.
//!
//! **Core 1 is never stalled through RTC_CNTL while it runs** (as built after the bench hang of
//! 2026-12-12, design D7). The first design stalled it (esp-hal `park_core`, esp-storage
//! `multicore_auto_park()`) at whatever instruction it was on; on the v3.0 board about one store
//! in three then froze core 0 on an SPI1 register load inside `esp_rom_spiflash_read` (TG0
//! watchdog reset, record lost), even with the RAPI UART FIFO reads under the critical section
//! (errata CPU-3.21, `rapi_link::read_chunk`, kept). The 2026-12-09 bench froze too when
//! esp-storage parked core 1 holding the global critical section (alternative A0). Core 1 is now
//! interrupted and spins in IRAM with nothing held, as ESP-IDF does: `FlashStorage` is switched to
//! `multicore_ignore()`, which is sound only because every call below is made on core 0
//! ([`on_core0`]) with core 1 held or not running (single layout, or before `main` starts it).
//! When core 1 runs but does not answer within [`HOLD_TIMEOUT`] the call is refused with
//! `IoTimeout` and nothing is written (the record map keeps the old record; m1-config retries).
//!
//! esp-storage's `OtherCoreRunning` refusal comes only from `MultiCoreStrategy::Error`, the
//! default of `FlashStorage::new`: `storage::boot` switches to `multicore_auto_park()` (the APP
//! CPU is parked at the top of `main` on the classic chip, so that does nothing) and
//! [`ParkedFlash::new`] to `multicore_ignore()`; `FlashStorage::new` consumes the one `FLASH`
//! peripheral, so no instance with the default strategy can exist.
//!
//! Test images can switch the read and write path back for the bench (`/debug/flash-hold`):
//! `rtc` stalls core 1 as the first design did (to reproduce the hang), `unheld` reads with core 1
//! running (writes and erases stay held).
//!
//! Every image counts the sector erases since boot by partition (`nvs`, `otadata`, app, other;
//! [`erases`], served in `/api/v1/info`, task 7.2), in RAM only, and logs a warning when an
//! operation goes on without a control turn (step 2's timeout).
//!
//! Used only by the `config` task on core 0, after core 1 started (the boot reads and the
//! first-boot format use the raw `FlashStorage` before that, design D2). A call must run to
//! completion (the record map's rule).

use core::cell::Cell;
use core::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use api::state::FlashErases;
use embassy_sync::blocking_mutex::Mutex;
use embassy_time::{Duration, Instant, Timer};
use embedded_storage_async::nor_flash::{
    ErrorType, MultiwriteNorFlash, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
};
use esp_hal::system::Cpu;
use esp_storage::{FlashStorage, FlashStorageError};
use log::warn;
use nvs_map::{FlashRegions, PartitionKind};
use static_cell::ConstStaticCell;

use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::shared::{CORE1_ALIVE, CORE1_WAKE};

/// Minimum time between the end of one write or erase call and the start of the next.
pub const SPACING: Duration = Duration::from_millis(20);
/// Longest wait for a control turn before an operation.
pub const TURN_WAIT: Duration = Duration::from_millis(100);
const TURN_POLL: Duration = Duration::from_millis(1);
/// Longest wait for core 1 to be held before a flash call is refused (core 1 answers in
/// microseconds unless it is hung; then the watchdog resets, design D9).
pub const HOLD_TIMEOUT: Duration = Duration::from_millis(100);
/// Pause between two hold requests core 1 did not answer, outside the critical section.
const RETRY_GAP: Duration = Duration::from_micros(100);
/// Largest piece of a write or read done under one hold.
pub const CHUNK: usize = 1024;
const SECTOR: u32 = FlashStorage::SECTOR_SIZE;

// The record map's layout depends on the flash geometry; `tools/nova-nvs` builds images with
// `nvs_map::RamFlash`, which must match this flash.
const _: () = assert!(FlashStorage::WORD_SIZE as usize == nvs_map::FLASH_WORD);
const _: () = assert!(FlashStorage::READ_SIZE == nvs_map::FLASH_WORD);
const _: () = assert!(SECTOR as usize == nvs_map::FLASH_SECTOR);

#[repr(C, align(4))]
pub struct Chunk([u8; CHUNK]);

static CHUNK_BUF: ConstStaticCell<Chunk> = ConstStaticCell::new(Chunk([0; CHUNK]));

/// Sector erases since boot, indexed by `PartitionKind` (task 7.2, `/api/v1/info`): RAM only,
/// never stored. Every sector erase call is counted, failed ones too (it may have erased).
static ERASES: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
/// What each sector is counted as, from the partition table read at boot (`set_regions`).
static REGIONS: Mutex<CS, Cell<FlashRegions>> = Mutex::new(Cell::new(FlashRegions::new()));

/// Boot: the partition kinds the erase counters use.
pub fn set_regions(regions: FlashRegions) {
    REGIONS.lock(|r| r.set(regions));
}

/// Count one sector erase at flash offset `at`. Never inside the parked closure (it takes the
/// critical section, D7 step 4).
pub fn count_erase(at: u32) {
    let kind = REGIONS.lock(|r| r.get().kind(at));
    if let Some(count) = ERASES.get(kind as usize) {
        count.fetch_add(1, Ordering::Relaxed);
    }
}

/// The erase counters, for `/api/v1/info`.
pub fn erases() -> FlashErases {
    let n = |kind: PartitionKind| {
        ERASES
            .get(kind as usize)
            .map_or(0, |c| c.load(Ordering::Relaxed))
    };
    FlashErases {
        nvs: n(PartitionKind::Nvs),
        otadata: n(PartitionKind::Otadata),
        app: n(PartitionKind::App),
        other: n(PartitionKind::Other),
    }
}

pub struct ParkedFlash {
    flash: FlashStorage<'static>,
    buf: &'static mut Chunk,
    last_op_end: Option<Instant>,
}

/// esp-storage's error, as a NOR flash error.
#[derive(Clone, Copy, Debug)]
pub struct FlashError(pub FlashStorageError);

impl NorFlashError for FlashError {
    fn kind(&self) -> NorFlashErrorKind {
        match self.0 {
            FlashStorageError::NotAligned => NorFlashErrorKind::NotAligned,
            FlashStorageError::OutOfBounds => NorFlashErrorKind::OutOfBounds,
            _ => NorFlashErrorKind::Other,
        }
    }
}

impl ParkedFlash {
    /// Takes the one `FlashStorage` (switched to `multicore_ignore` here: every call goes through
    /// `exclusive`, so no caller can forget the hold).
    /// Panics if called twice (the static buffer): there is one flash owner.
    pub fn new(flash: FlashStorage<'static>) -> Self {
        ParkedFlash {
            // SAFETY: every call is made by `exclusive`, on core 0, with core 1 held in its IRAM
            // spin or not running (module doc).
            flash: unsafe { flash.multicore_ignore() },
            buf: CHUNK_BUF.take(),
            last_op_end: None,
        }
    }

    /// Step 1 of D7: the spacing since the previous write or erase.
    async fn space(&self) {
        if let Some(end) = self.last_op_end {
            #[cfg(feature = "test-hooks")]
            crate::hooks::note_paced(true);
            Timer::at(end + SPACING).await;
            #[cfg(feature = "test-hooks")]
            crate::hooks::note_paced(false);
        }
    }
}

/// Step 2 of D7: let core 1 complete a turn, or give up after [`TURN_WAIT`] with a warning (the
/// spec's "a turn between two operations" did not hold for this one; task 7.2 counts them).
async fn core1_turn() {
    #[cfg(feature = "test-hooks")]
    crate::hooks::note_paced(true);
    let seen = CORE1_ALIVE.load(Ordering::Acquire);
    CORE1_WAKE.signal(());
    let deadline = Instant::now() + TURN_WAIT;
    while CORE1_ALIVE.load(Ordering::Acquire) == seen && Instant::now() < deadline {
        Timer::after(TURN_POLL).await;
    }
    let turned = CORE1_ALIVE.load(Ordering::Acquire) != seen;
    if !turned {
        warn!("flash: no control turn within 100 ms, the operation goes on");
    }
    #[cfg(feature = "test-hooks")]
    crate::hooks::note_paced(false);
    #[cfg(feature = "test-hooks")]
    crate::hooks::note_turn_wait(
        TURN_WAIT
            .checked_sub(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_default(),
        turned,
    );
}

/// How core 1 is kept off the flash: [`HOLD_IPC`] always on release images; test images can switch
/// to the bench diagnostics of the module doc (`/debug/flash-hold`).
pub const HOLD_IPC: u8 = 0;
/// Diagnostic: stall core 1 through RTC_CNTL around every call, as the first design did.
pub const HOLD_RTC: u8 = 1;
/// Diagnostic: reads with core 1 running; writes and erases stay held.
pub const HOLD_READS_UNHELD: u8 = 2;
static HOLD_MODE: AtomicU8 = AtomicU8::new(HOLD_IPC);

/// Test images: switch the hold mode (`/debug/flash-hold`).
#[cfg(feature = "test-hooks")]
pub fn set_hold_mode(mode: u8) {
    HOLD_MODE.store(mode, Ordering::Relaxed);
}

/// The hold mode in force.
pub fn hold_mode() -> u8 {
    if cfg!(feature = "test-hooks") {
        HOLD_MODE.load(Ordering::Relaxed)
    } else {
        HOLD_IPC
    }
}

/// Step 4 of D7: one esp-storage call on core 0, inside the global critical section, with core 1
/// held in its IRAM spin when it runs (`hold`). `Err` when core 1 runs but was not held within
/// [`HOLD_TIMEOUT`]: then `op` did not run. Test images record the longest call (task 5.2), the
/// longest read (task 7.2) and the hold figures (`/debug/stats`).
///
/// Blocking on purpose: core 1 answers within microseconds unless it is waiting for the lock core 0
/// holds (then the next try, [`RETRY_GAP`] later, succeeds) or it is hung (the watchdog resets,
/// D9). An await here would put a timer in every read future of the record map, and those live in
/// the `config` task's static future, which the classic chip's RAM budget (D14) cannot grow.
fn exclusive<T>(
    read: bool,
    mut op: impl FnMut() -> Result<T, FlashStorageError>,
) -> Result<Result<T, FlashStorageError>, FlashError> {
    on_core0()?;
    let deadline = Instant::now() + HOLD_TIMEOUT;
    let mut retries = 0u32;
    loop {
        let started = Instant::now();
        let mode = hold_mode();
        if !crate::cores::app_cpu_running() || (read && mode == HOLD_READS_UNHELD) {
            let res = critical_section::with(|_| op());
            note_op(started, read);
            return Ok(res);
        }
        if mode == HOLD_RTC {
            let res = critical_section::with(|_| rtc_stalled(&mut op));
            note_op(started, read);
            return Ok(res);
        }
        if crate::hold::armed() {
            if let Some((res, answered)) = critical_section::with(|_| crate::hold::attempt(&mut op))
            {
                note_op(started, read);
                #[cfg(feature = "test-hooks")]
                crate::hooks::note_hold(answered, retries);
                let _ = answered;
                return Ok(res);
            }
            retries = retries.saturating_add(1);
        }
        if Instant::now() >= deadline {
            warn!(
                "flash: core 1 not held within 100 ms ({} tries), call refused",
                retries
            );
            #[cfg(feature = "test-hooks")]
            crate::hooks::note_hold_timeout();
            return Err(FlashError(FlashStorageError::IoTimeout));
        }
        embassy_time::block_for(RETRY_GAP);
        // Not in the call's time (`note_op` starts again): the store split shows it apart.
        #[cfg(feature = "test-hooks")]
        crate::hooks::note_hold_retry(started.elapsed());
    }
}

/// The first design's park, kept for the `rtc` bench diagnostic only: stall core 1 at whatever
/// instruction it is on. Inside the global critical section, so core 1 holds no esp-sync lock.
/// Through the registers (`cores::rtc_stall_app_cpu`): esp-hal 1.3.0's `park_core` parks over IPC
/// instead, and would wait for ever here for a core 1 spinning on the lock core 0 holds.
fn rtc_stalled<T>(op: &mut impl FnMut() -> T) -> T {
    // SAFETY: core 0 runs this (`exclusive`) and stalls core 1 only, inside the global critical
    // section; core 1 is released before returning.
    unsafe { crate::cores::rtc_stall_app_cpu(true) };
    let out = op();
    // SAFETY: as above.
    unsafe { crate::cores::rtc_stall_app_cpu(false) };
    out
}

#[cfg(feature = "test-hooks")]
fn note_op(started: Instant, read: bool) {
    crate::hooks::note_flash_op(started.elapsed(), read);
}

#[cfg(not(feature = "test-hooks"))]
fn note_op(_started: Instant, _read: bool) {}

/// Refuse to touch the flash from core 1 (step 4 holds only on core 0).
fn on_core0() -> Result<(), FlashError> {
    if Cpu::current() == Cpu::ProCpu {
        Ok(())
    } else {
        Err(FlashError(FlashStorageError::NotSupported))
    }
}

fn piece_offset(offset: u32, index: usize) -> Result<u32, FlashError> {
    u32::try_from(index * CHUNK)
        .ok()
        .and_then(|d| offset.checked_add(d))
        .ok_or(FlashError(FlashStorageError::OutOfBounds))
}

impl ErrorType for ParkedFlash {
    type Error = FlashError;
}

impl ReadNorFlash for ParkedFlash {
    const READ_SIZE: usize = FlashStorage::READ_SIZE;

    async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        on_core0()?;
        for (i, piece) in bytes.chunks_mut(CHUNK).enumerate() {
            let at = piece_offset(offset, i)?;
            let (flash, buf) = (&mut self.flash, &mut self.buf.0[..piece.len()]);
            exclusive(true, || flash.read_nor(at, buf))?.map_err(FlashError)?;
            piece.copy_from_slice(&self.buf.0[..piece.len()]);
        }
        Ok(())
    }

    fn capacity(&self) -> usize {
        self.flash.capacity()
    }
}

impl NorFlash for ParkedFlash {
    const WRITE_SIZE: usize = FlashStorage::WRITE_SIZE;
    const ERASE_SIZE: usize = FlashStorage::ERASE_SIZE;

    async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        on_core0()?;
        self.space().await;
        let mut res = Ok(());
        for (i, piece) in bytes.chunks(CHUNK).enumerate() {
            let at = piece_offset(offset, i)?;
            core1_turn().await;
            let buf = &mut self.buf.0[..piece.len()];
            buf.copy_from_slice(piece);
            let (flash, data) = (&mut self.flash, &*buf);
            let _quiet = crate::reader_bus::quiet().await;
            res =
                exclusive(false, || flash.write_nor(at, data)).and_then(|r| r.map_err(FlashError));
            if res.is_err() {
                break;
            }
        }
        self.last_op_end = Some(Instant::now());
        res
    }

    async fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        if to < from {
            return Err(FlashError(FlashStorageError::OutOfBounds));
        }
        on_core0()?;
        self.space().await;
        let (mut at, mut res) = (from, Ok(()));
        while at < to && res.is_ok() {
            let end = at.saturating_add(SECTOR).min(to);
            core1_turn().await;
            let _quiet = crate::reader_bus::quiet().await;
            let flash = &mut self.flash;
            res = match exclusive(false, || flash.erase(at, end)) {
                Ok(r) => {
                    count_erase(at);
                    r.map_err(FlashError)
                }
                Err(refused) => Err(refused),
            };
            at = end;
        }
        self.last_op_end = Some(Instant::now());
        res
    }
}

/// esp-storage 0.10.0 and 0.11.0 (same `nor_flash.rs`) `write_nor` programs the words in place
/// (no read-erase-write) and `FlashStorage` is `MultiwriteNorFlash`: the record map writes a torn
/// item's CRC word again to mark it erased (nvs-map `RecordMap`, design D7).
impl MultiwriteNorFlash for ParkedFlash {}
