//! A read cache under the record map (change `m1-firmware-integration` design D7, the remedy of
//! the task 9.4 gate): the bytes of the map in [`LINE`]-byte lines on the heap, so a store reads
//! each part of the map from the flash about once instead of once per lookup.
//!
//! Why: `sequential-storage` 8.0.2, uncached, looks every item of the page it collects up again
//! by scanning the newer pages item by item (`migrate_items` → `fetch_item_with_location`): on
//! an aged 5-sector map one installer store made 69,228 read calls of 4 to 520 bytes (831 KB)
//! over a 20 KiB partition, and each call is a core-1 hold on the target. The cache changes no
//! byte the map sees, only how often the flash is asked:
//!
//! - **Coherent by construction.** Every write and erase of the map goes through this layer and
//!   first drops the lines it touches, whatever its result (a failed call may have changed
//!   bytes). A write is never copied into a line, so the read-back of a store
//!   (`RecordMap::put`) and the check after a repair read the flash itself, and a write the
//!   flash dropped is still seen. `RecordMap::outside` passes this layer by: it never writes the
//!   map's range, and the cache is empty between map calls.
//! - **One map call at a time.** [`Cached::clear`] frees every line; `RecordMap` calls it at the
//!   start and the end of each public call, so nothing is kept between calls (no RAM held at
//!   rest, and a change of the flash between two calls, bit rot included, is read fresh). Inside
//!   one call a cached byte is the byte read earlier in the same call, as if the flash had been
//!   read then.
//! - **Bounded and fallible.** At most [`MAX_LINES`] lines (the whole 20 KiB `nvs` partition),
//!   each taken only when the owner's [`CacheAdmit`] allows it and the allocator gives it
//!   (`try_reserve_exact`: a refusal never reaches the allocation error handler). Direct-mapped
//!   (one slot per line address modulo [`MAX_LINES`], so a lookup is one comparison): a slot
//!   without a buffer of its own takes the least recently used slot's when no new one is
//!   admitted; with none at all the read goes to the flash as before. After a refusal (owner or
//!   allocator) no heap is asked for during the next [`RETRY_READS`] reads, so a short heap dip
//!   costs a store a few hundred reads, not the rest of the call, and a lasting one costs one
//!   refused ask per [`RETRY_READS`] reads. A slot whose fill failed is left empty and the error
//!   is the read's.
//! - **Yields** (optional, [`Cached::set_yield`]): once the map has run for the owner's budget
//!   since its task last really resumed (the first poll after a `Pending`: a yield, or a write
//!   or erase call of the owner that pended), the next read returns `Pending` once (waking
//!   itself), so the executor that runs the map runs its other tasks during a collection. The
//!   budget runs on across map calls and across flash calls that did not pend; the clock is read
//!   every [`CLOCK_EVERY`] reads, so a stretch without a yield is at most the budget plus what
//!   runs between two looks at the clock (one flash call that did not pend, such as an erase).
//!   Whatever the clock says, a yield comes at the latest [`YIELD_MAX_READS`] reads after the
//!   last resume (a fallback for a stopped clock: on the ESP32, about 40 ms of cached reads,
//!   about 200 ms uncached). The yields follow compute time, not read count: a yield costs
//!   whatever the other tasks then run (one HTTP request is a few ms on the target), so a count
//!   fitted to one chip is too many on another. Off by default: `RamFlash` callers poll once and expect `Ready`.
//!
//! Lines start on multiples of [`LINE`]: the map's range starts and ends on erase-sector
//! boundaries (`MapConfig`), so a line never crosses its edge.

use alloc::vec::Vec;
use core::future::{poll_fn, Future};
use core::pin::{pin, Pin};
use core::task::{Context, Poll};

use embedded_storage_async::nor_flash::{ErrorType, MultiwriteNorFlash, NorFlash, ReadNorFlash};

/// Bytes per line: one flash read call fills one (one core-1 hold on the target, under its
/// 1 KiB piece), and a write drops only the line or two it touches.
pub const LINE: usize = 512;
/// Slots (and most lines held): 40 × 512 B = the 20 KiB `nvs` partition of both partition
/// tables, whose 40 lines then each have a slot of their own.
pub const MAX_LINES: usize = 40;

/// Lines a collecting store needs so that each page it scans is read about once (the firmware
/// admits them down to its HTTP heap floor, design D14). Measured on the aged map of the L2 and
/// bench images (`tools/nova-nvs/tests/wear.rs`): the lookups of a collection touch the first
/// and last line of all five pages (the page markers, 10 lines), the newest closed page (8), the
/// source and the target lines; at 16 lines the least recently used line is always about to be
/// needed again (2,072 reads), at 18 the reads fall to 262. 24 keeps 6 lines of margin.
pub const HOT_LINES: usize = 24;

/// Reads after a refusal during which no heap is asked for (module doc), so a refused ask costs
/// at most one admission check and one failed reservation per that many reads.
pub const RETRY_READS: u16 = 256;

/// Where a read call of the map or a yield starts and ends, for the owner's timing probe (feature
/// `probe`, test images: design D7, the task 9.4 store timing on silicon).
#[cfg(feature = "probe")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    /// A read call of the map begins (every logical read, whether lines or the flash serve it).
    ReadBegins,
    /// That read call ends successfully (an error skips it: the owner drops that one read).
    ReadEnds,
    /// The read future is about to return `Pending` for a yield.
    YieldBegins,
    /// The executor polled it again.
    YieldEnds,
}

/// The owner's probe (feature `probe`); the default does nothing.
#[cfg(feature = "probe")]
pub type CacheProbe = fn(Probe);

#[cfg(feature = "probe")]
fn no_probe(_: Probe) {}

/// Read calls between two looks at the owner's clock while yields are on (module doc).
pub const CLOCK_EVERY: u16 = 16;
/// Most read calls between two yields while yields are on, whatever the clock says.
pub const YIELD_MAX_READS: u16 = 4096;

/// The owner's monotonic clock in µs (wrapping), for the yield budget.
pub type CacheClock = fn() -> u32;

fn no_clock() -> u32 {
    0
}

/// Whether the cache, holding `held` bytes of lines, may take `more` bytes of heap now: one
/// [`LINE`], or before the first line its table of slots (`held` 0). The firmware keeps its
/// free-heap floor; the host default always says yes.
pub type CacheAdmit = fn(held: usize, more: usize) -> bool;

/// The default [`CacheAdmit`]: always.
pub fn always(_held: usize, _more: usize) -> bool {
    true
}

/// One direct-mapped slot: the line it holds, if any, its last use (the cache's clock then)
/// and its buffer (empty: none).
struct Slot {
    at: Option<u32>,
    used: u32,
    data: Vec<u8>,
}

/// Heap the table of slots takes while the cache holds any line (the firmware's heap rules
/// count it, `m1-ota` D4).
pub const SLOT_TABLE_BYTES: usize = MAX_LINES * core::mem::size_of::<Slot>();

/// See [`Cached::find`].
enum Source {
    Line(usize),
    Fill(usize),
    Flash,
}

/// The flash under the map's guard, with the read cache of the module doc. Few fields: it lives
/// in the `config` task's static future on the target (design D14).
pub(crate) struct Cached<F> {
    pub(crate) inner: F,
    slots: Vec<Slot>,
    admit: CacheAdmit,
    /// Yield once the map has run this long since its last await (µs, 0: never), the clock,
    /// the time of that await, and the reads since the last yield.
    yield_budget_us: u32,
    now_us: CacheClock,
    resumed_us: u32,
    since_yield: u16,
    /// Counts lookups, for the least recently used buffer.
    clock: u32,
    /// Reads left before heap is asked for again after a refusal (0: ask).
    retry_in: u16,
    #[cfg(feature = "probe")]
    probe: CacheProbe,
}

impl<F> Cached<F> {
    /// A new line buffer, if no refusal is recent, the owner admits it and the allocator gives
    /// it; a refusal holds the asks back for [`RETRY_READS`] reads.
    fn new_buffer(&mut self) -> Option<Vec<u8>> {
        if self.retry_in > 0 {
            return None;
        }
        let held = self.slots.iter().filter(|s| !s.data.is_empty()).count() * LINE;
        let mut data = Vec::new();
        if (self.admit)(held, LINE) && data.try_reserve_exact(LINE).is_ok() {
            data.resize(LINE, 0xFF);
            return Some(data);
        }
        self.retry_in = RETRY_READS;
        None
    }
}

impl<F: NorFlash> Cached<F> {
    /// Lines need the erase sector to be whole lines (true of the target and `RamFlash`);
    /// otherwise every read goes to the flash.
    const LINES_FIT: bool = F::ERASE_SIZE.is_multiple_of(LINE) && LINE.is_multiple_of(F::READ_SIZE);

    pub(crate) fn new(inner: F) -> Self {
        Cached {
            inner,
            slots: Vec::new(),
            admit: always,
            yield_budget_us: 0,
            now_us: no_clock,
            resumed_us: 0,
            since_yield: 0,
            clock: 0,
            retry_in: 0,
            #[cfg(feature = "probe")]
            probe: no_probe,
        }
    }

    #[cfg(feature = "probe")]
    pub(crate) fn set_probe(&mut self, probe: CacheProbe) {
        self.probe = probe;
    }

    pub(crate) fn set_admit(&mut self, admit: CacheAdmit) {
        self.admit = admit;
    }

    pub(crate) fn set_yield(&mut self, budget_us: u32, now_us: CacheClock) {
        (self.yield_budget_us, self.now_us) = (budget_us, now_us);
    }

    /// Free every line (the start and end of each map call, module doc). The yield budget runs
    /// on: the start of a call is not a resume.
    pub(crate) fn clear(&mut self) {
        self.slots = Vec::new();
        (self.clock, self.retry_in) = (0, 0);
    }

    /// The map's task really resumed at `at_us` (the first poll after a `Pending`): the budget
    /// starts again.
    fn resumed_at(&mut self, at_us: u32) {
        if self.yield_budget_us > 0 {
            (self.resumed_us, self.since_yield) = (at_us, 0);
        }
    }

    /// Whether this read call yields first: past the budget (looked at every [`CLOCK_EVERY`]
    /// reads) or [`YIELD_MAX_READS`] reads since the last yield.
    fn yield_due(&mut self) -> bool {
        if self.yield_budget_us == 0 {
            return false;
        }
        self.since_yield = self.since_yield.saturating_add(1);
        self.since_yield >= YIELD_MAX_READS
            || (self.since_yield.is_multiple_of(CLOCK_EVERY)
                && (self.now_us)().wrapping_sub(self.resumed_us) >= self.yield_budget_us)
    }

    /// Empty every slot whose line overlaps `from..to`.
    fn drop_lines(&mut self, from: u32, to: u32) {
        for slot in &mut self.slots {
            if slot
                .at
                .is_some_and(|at| at < to && from < at.saturating_add(LINE as u32))
            {
                slot.at = None;
            }
        }
    }

    /// Where the line at `start` comes from: its slot holding it, its slot to fill first (with
    /// a buffer), or the flash.
    fn find(&mut self, start: u32) -> Source {
        let i = (start / LINE as u32) as usize % MAX_LINES;
        if self.slots.is_empty() && !self.make_slots() {
            return Source::Flash;
        }
        self.clock = self.clock.wrapping_add(1);
        let now = self.clock;
        let Some(slot) = self.slots.get_mut(i) else {
            return Source::Flash;
        };
        slot.used = now;
        if slot.at == Some(start) {
            return Source::Line(i);
        }
        if slot.data.is_empty() && !self.give_buffer(i) {
            return Source::Flash;
        }
        if let Some(slot) = self.slots.get_mut(i) {
            slot.at = None;
        }
        Source::Fill(i)
    }

    /// The table of empty slots, if admitted and allocated.
    fn make_slots(&mut self) -> bool {
        let table = MAX_LINES * core::mem::size_of::<Slot>();
        if self.retry_in > 0 {
            return false;
        }
        if !(self.admit)(0, table) || self.slots.try_reserve_exact(MAX_LINES).is_err() {
            self.retry_in = RETRY_READS;
            return false;
        }
        self.slots.resize_with(MAX_LINES, || Slot {
            at: None,
            used: 0,
            data: Vec::new(),
        });
        true
    }

    /// A buffer for slot `i`: a new one if admitted and allocated (not asked for a while after a
    /// refusal), else the least recently used slot's (that slot is emptied).
    fn give_buffer(&mut self, i: usize) -> bool {
        let data = match self.new_buffer() {
            Some(data) => data,
            None => {
                let donor = self
                    .slots
                    .iter_mut()
                    .filter(|s| !s.data.is_empty())
                    .min_by_key(|s| s.used);
                let Some(donor) = donor else {
                    return false;
                };
                donor.at = None;
                core::mem::take(&mut donor.data)
            }
        };
        match self.slots.get_mut(i) {
            Some(slot) => {
                slot.data = data;
                true
            }
            None => false,
        }
    }
}

/// Awaits the future `op` makes, and gives the clock at its last real resume (the first poll
/// after a `Pending`), or `None` if it never pended: a flash call that did not pend ran on the
/// yield budget. `op` makes the future in place: taken by value, it would sit twice in this
/// future (the argument, then the pinned copy), and the `config` task's future is on the core-0
/// stack's budget (m1-firmware-integration D14).
async fn noting_resume<T, O: Future<Output = T>>(
    now_us: CacheClock,
    op: impl FnOnce() -> O,
) -> (T, Option<u32>) {
    let mut op = pin!(op());
    let (mut pended, mut resumed) = (false, None);
    let out = poll_fn(|cx| {
        if pended {
            resumed = Some(now_us());
        }
        let poll = op.as_mut().poll(cx);
        pended |= poll.is_pending();
        poll
    })
    .await;
    (out, resumed)
}

/// `Pending` once, waking its task: lets the executor run its other tasks.
struct YieldNow(bool);

impl Future for YieldNow {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            return Poll::Ready(());
        }
        self.0 = true;
        cx.waker().wake_by_ref();
        Poll::Pending
    }
}

impl<F: ErrorType> ErrorType for Cached<F> {
    type Error = F::Error;
}

impl<F: NorFlash> ReadNorFlash for Cached<F> {
    const READ_SIZE: usize = F::READ_SIZE;

    /// Few locals live across an await (they are part of the `config` task's static future on
    /// the target, design D14): the offset, the buffer and how much of it is done.
    async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        #[cfg(feature = "probe")]
        (self.probe)(Probe::ReadBegins);
        if !Self::LINES_FIT {
            return self.inner.read(offset, bytes).await;
        }
        self.retry_in = self.retry_in.saturating_sub(1);
        if self.yield_due() {
            #[cfg(feature = "probe")]
            (self.probe)(Probe::YieldBegins);
            YieldNow(false).await;
            #[cfg(feature = "probe")]
            (self.probe)(Probe::YieldEnds);
            self.resumed_at((self.now_us)());
        }
        let mut done = 0;
        while let Some(rest) = bytes.get_mut(done..).filter(|r| !r.is_empty()) {
            let at = offset.saturating_add(done as u32);
            let (start, skip) = (at - at % LINE as u32, at as usize % LINE);
            let len = rest.len().min(LINE - skip);
            // One await below, whatever the source: a fill reads the whole line, then the
            // next turn of the loop copies from it; without any line the rest is read directly
            // in one call, as without the cache (it starts on a read-size boundary). Only
            // `done` and the filled slot's index live across it.
            let (from, into, filled) = match self.find(start) {
                Source::Line(i) => {
                    let src = self.slots.get(i).and_then(|l| l.data.get(skip..skip + len));
                    if let (Some(src), Some(piece)) = (src, rest.get_mut(..len)) {
                        piece.copy_from_slice(src);
                        done += len;
                        continue;
                    }
                    (at, rest, None)
                }
                Source::Fill(i) => match self.slots.get_mut(i) {
                    Some(slot) => (start, slot.data.as_mut_slice(), Some(i)),
                    None => (at, rest, None),
                },
                Source::Flash => (at, rest, None),
            };
            done += into.len() * usize::from(filled.is_none());
            self.inner.read(from, into).await?;
            if let Some(slot) = filled.and_then(|i| self.slots.get_mut(i)) {
                slot.at = Some(from);
            }
        }
        #[cfg(feature = "probe")]
        (self.probe)(Probe::ReadEnds);
        Ok(())
    }

    fn capacity(&self) -> usize {
        self.inner.capacity()
    }
}

impl<F: NorFlash> NorFlash for Cached<F> {
    const WRITE_SIZE: usize = F::WRITE_SIZE;
    const ERASE_SIZE: usize = F::ERASE_SIZE;

    async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        self.drop_lines(offset, offset.saturating_add(len));
        // The owner's flash may pend (the firmware paces writes and erases, design D7).
        let (written, resumed) =
            noting_resume(self.now_us, || self.inner.write(offset, bytes)).await;
        if let Some(at_us) = resumed {
            self.resumed_at(at_us);
        }
        written
    }

    async fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        self.drop_lines(from, to);
        let (erased, resumed) = noting_resume(self.now_us, || self.inner.erase(from, to)).await;
        if let Some(at_us) = resumed {
            self.resumed_at(at_us);
        }
        erased
    }
}

impl<F: MultiwriteNorFlash> MultiwriteNorFlash for Cached<F> {}
