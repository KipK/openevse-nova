//! `ParkedFlash`: the one `FlashStorage`, behind the async NOR flash interface the record map
//! needs, with the parking rules of design D7 (safety review 0.2: sound).
//!
//! For each write or erase call:
//! 1. at least [`SPACING`] after the previous operation ended;
//! 2. `CORE1_WAKE` is raised and the call waits up to [`TURN_WAIT`] for `CORE1_ALIVE` to move
//!    (one completed control turn); after that it goes on, a hung core 1 is the watchdog's job;
//! 3. the data is copied into a static word-aligned [`CHUNK`]-byte buffer, so esp-storage never
//!    uses its 4 KiB stack copy; a larger write is split into chunks, each with its own turn
//!    wait and park (the spacing is per call); an erase is split per sector the same way;
//! 4. the esp-storage call, with `multicore_auto_park()`, runs inside `critical_section::with`
//!    on core 0 with **nothing else in that closure**: no log, allocation, channel or `Signal`
//!    (core 1 may be parked holding an esp-sync lock; anything else risks a deadlock).
//!
//! The order in step 4 is load-bearing. esp-storage 0.10.0 parks core 1 in
//! `MultiCoreStrategy::pre_write` (`src/common.rs`, called by `with` around every sector write
//! and erase) at whatever instruction core 1 is on, *before* it takes its own lock. Called
//! alone (design D7 alternative A0), core 1 can be parked holding the global critical section
//! and a core-0 interrupt then spins on it forever: on the bench (2026-12-09, design "Owner
//! answers") the spike `spikes/fw-nostd` with `multicore_auto_park()` alone froze the whole
//! chip during a 2 MB OTA (no ARP, power cycle needed). Taking the critical section on core 0
//! first means core 1 is never parked inside one, and core 0 takes no interrupt until core 1
//! runs again. Every esp-storage call below is therefore made only from inside
//! `critical_section::with`, after the spacing and the turn wait, and only on core 0
//! ([`on_core0`]: from core 1, esp-storage would park core 0 instead).
//!
//! esp-storage's `OtherCoreRunning` refusal (task 1.6, esp-storage 0.10.0 `src/common.rs`) comes
//! only from `MultiCoreStrategy::Error`, the default of `FlashStorage::new`, and from nothing
//! else: [`ParkedFlash::new`] and `storage::boot` both switch to `multicore_auto_park()` before
//! the first call, `pre_write` of `AutoPark` never returns it (it parks a running core, or does
//! nothing when the core is already stalled), and `FlashStorage::new` consumes the one `FLASH`
//! peripheral, so no other instance with the default strategy can exist (`storage::boot` hands
//! its instance to `ParkedFlash::new`). The APP CPU is parked at the top of
//! `main` on the classic chip, so even the boot-time format starts with the other core stalled.
//!
//! The same critical section keeps core 1 out of a UART FIFO read while it is parked: a FIFO read
//! stopped midway hangs every later APB access of both CPUs (ESP32 errata CPU-3.21), here core 0's
//! SPI1 registers inside the ROM flash routine, while core 1 stays stalled (bench, 2026-12-12: TG0
//! watchdog resets in `esp_rom_spiflash_read`, about one store in three). Core 1 reads the RAPI
//! UART FIFO only inside `critical_section::with` (`rapi_link::read_chunk`); any new FIFO reader
//! on core 1 (UART, I2S) must do the same. Assumption: the erratum concerns FIFO *reads* only (it
//! says writes are not affected, and esp-hal masks interrupts around reads only), so core 1's TX
//! FIFO writes in `write_async` stay outside the critical section.
//!
//! Reads are not parked by esp-storage; this wrapper parks core 1 around each read itself, in
//! the same critical section, without the spacing or the turn wait, in chunks of at most
//! [`CHUNK`] bytes so each park stays short.
//!
//! Every image counts the sector erases since boot by partition (`nvs`, `otadata`, app, other;
//! [`erases`], served in `/api/v1/info`, task 7.2), in RAM only, and logs a warning when an
//! operation goes on without a control turn (step 2's timeout).
//!
//! Used only by the `config` task on core 0, after core 1 started (the boot reads and the
//! first-boot format use the raw `FlashStorage` before that, design D2). A call must run to
//! completion (the record map's rule).

use core::cell::Cell;
use core::sync::atomic::{AtomicU32, Ordering};

use api::state::FlashErases;
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex as CS};
use embassy_time::{Duration, Instant, Timer};
use embedded_storage_async::nor_flash::{
    ErrorType, MultiwriteNorFlash, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
};
use esp_hal::peripherals::CPU_CTRL;
use esp_hal::system::{Cpu, CpuControl, is_running};
use esp_storage::{FlashStorage, FlashStorageError};
use log::warn;
use nvs_map::{FlashRegions, PartitionKind};
use static_cell::ConstStaticCell;

use crate::shared::{CORE1_ALIVE, CORE1_WAKE};

/// Minimum time between the end of one write or erase call and the start of the next.
pub const SPACING: Duration = Duration::from_millis(20);
/// Longest wait for a control turn before an operation.
pub const TURN_WAIT: Duration = Duration::from_millis(100);
const TURN_POLL: Duration = Duration::from_millis(1);
/// Largest piece of a write or read done under one park.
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
    /// Takes the one `FlashStorage` (switched to auto-park here, so no caller can forget it).
    /// Panics if called twice (the static buffer): there is one flash owner.
    pub fn new(flash: FlashStorage<'static>) -> Self {
        ParkedFlash {
            flash: flash.multicore_auto_park(),
            buf: CHUNK_BUF.take(),
            last_op_end: None,
        }
    }

    /// Step 1 of D7: the spacing since the previous write or erase.
    async fn space(&self) {
        if let Some(end) = self.last_op_end {
            Timer::at(end + SPACING).await;
        }
    }
}

/// Step 2 of D7: let core 1 complete a turn, or give up after [`TURN_WAIT`] with a warning (the
/// spec's "a turn between two operations" did not hold for this one; task 7.2 counts them).
async fn core1_turn() {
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
    crate::hooks::note_turn_wait(
        TURN_WAIT
            .checked_sub(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_default(),
        turned,
    );
}

/// `f` is one flash call, critical section included; test images record the longest one
/// (`/debug/stats`, task 5.2) and, for reads, the longest read (task 7.2). A plain call otherwise.
#[cfg(feature = "test-hooks")]
fn timed<T>(read: bool, f: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let out = f();
    crate::hooks::note_flash_op(started.elapsed(), read);
    out
}

#[cfg(not(feature = "test-hooks"))]
fn timed<T>(_read: bool, f: impl FnOnce() -> T) -> T {
    f()
}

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
            // SAFETY: only the stall bits of core 1 are touched, as esp-storage does for writes.
            let mut cpu = CpuControl::new(unsafe { CPU_CTRL::steal() });
            timed(true, || {
                critical_section::with(|_| {
                    // SAFETY: core 0 runs this (module doc) and parks core 1 only, inside the global
                    // critical section, so core 1 holds no critical section while parked (D7), and
                    // it is unparked before the closure returns on every path.
                    let parked = is_running(Cpu::AppCpu);
                    if parked {
                        unsafe { cpu.park_core(Cpu::AppCpu) };
                    }
                    let res = flash.read_nor(at, buf);
                    if parked {
                        cpu.unpark_core(Cpu::AppCpu);
                    }
                    res
                })
            })
            .map_err(FlashError)?;
            piece.copy_from_slice(buf);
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
            // Step 4: esp-storage parks core 1 inside this closure (module doc, bench hang).
            res = timed(false, || {
                critical_section::with(|_| flash.write_nor(at, data))
            });
            if res.is_err() {
                break;
            }
        }
        self.last_op_end = Some(Instant::now());
        res.map_err(FlashError)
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
            let flash = &mut self.flash;
            // Step 4: esp-storage parks core 1 inside this closure (module doc, bench hang).
            res = timed(false, || critical_section::with(|_| flash.erase(at, end)));
            count_erase(at);
            at = end;
        }
        self.last_op_end = Some(Instant::now());
        res.map_err(FlashError)
    }
}

/// esp-storage 0.10.0 `write_nor` programs the words in place (no read-erase-write) and
/// `FlashStorage` is `MultiwriteNorFlash`: the record map writes a torn item's CRC word again
/// to mark it erased (nvs-map `RecordMap`, design D7).
impl MultiwriteNorFlash for ParkedFlash {}
