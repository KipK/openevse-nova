//! An in-RAM NOR flash with the target's geometry ([`FLASH_WORD`], [`FLASH_SECTOR`]): the
//! backing store of `tools/nova-nvs` images and of the L1 tests. NOR semantics: a write only
//! clears bits, an erase sets a whole sector to `0xFF`, a word can be written again.

use core::ops::Range;

use embedded_storage_async::nor_flash::{
    ErrorType, MultiwriteNorFlash, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
};

use crate::{FLASH_SECTOR, FLASH_WORD};

/// Calls that reached the flash (the L1 "refused without any flash call" checks).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlashStats {
    pub reads: u32,
    pub writes: u32,
    pub erases: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RamFlashError {
    NotAligned,
    OutOfBounds,
    /// [`RamFlash::fail_writes`] is set, [`RamFlash::fail_call`] names this call, or the
    /// [`RamFlash::cut_after`] budget is spent.
    Injected,
}

impl NorFlashError for RamFlashError {
    fn kind(&self) -> NorFlashErrorKind {
        match self {
            RamFlashError::NotAligned => NorFlashErrorKind::NotAligned,
            RamFlashError::OutOfBounds => NorFlashErrorKind::OutOfBounds,
            RamFlashError::Injected => NorFlashErrorKind::Other,
        }
    }
}

/// Flash addresses start at 0: give the map the range `0..len`.
pub struct RamFlash<B> {
    bytes: B,
    stats: FlashStats,
    /// When set, every write and erase fails with [`RamFlashError::Injected`] and changes
    /// nothing (a flash I/O error).
    pub fail_writes: bool,
    /// When set, every write and erase reports success and changes nothing (a flash fault
    /// only a read-back can see).
    pub drop_writes: bool,
    /// A power cut: when set, writes and erases change only this many more bytes, in address
    /// order (an erase cut short leaves the rest of its sector as it was: a model, a real
    /// interrupted erase leaves the whole sector in an unknown state); the call that runs
    /// out, and every later one, fail with [`RamFlashError::Injected`] past that point.
    pub cut_after: Option<usize>,
    /// A refused call: the read, write or erase whose index (all three counted together, from
    /// 0 at [`RamFlash::new`], the sum of [`RamFlash::stats`]) equals this fails with
    /// [`RamFlashError::Injected`] and changes nothing (the firmware's `ParkedFlash` refusing a
    /// call when core 1 is not held in time, design D7).
    pub fail_call: Option<u32>,
    /// Dropped calls: the writes and erases whose index (those two counted together, from 0 at
    /// [`RamFlash::new`]: reads, which a read cache changes, do not shift it) is in this range
    /// report success and change nothing, as [`RamFlash::drop_writes`] does for all of them
    /// (the collection guard tests of design D17).
    pub drop_calls: Range<u32>,
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> RamFlash<B> {
    /// `bytes` is the whole flash, e.g. `[0xFF; N]` for an erased partition.
    pub fn new(bytes: B) -> Self {
        RamFlash {
            bytes,
            stats: FlashStats::default(),
            fail_writes: false,
            drop_writes: false,
            cut_after: None,
            fail_call: None,
            drop_calls: 0..0,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        self.bytes.as_ref()
    }

    /// Direct access, bypassing NOR rules and the counters (to damage a map in tests).
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        self.bytes.as_mut()
    }

    pub fn into_inner(self) -> B {
        self.bytes
    }

    pub fn stats(&self) -> FlashStats {
        self.stats
    }

    /// Count one call; `Err` when [`RamFlash::fail_call`] names it.
    fn call(&mut self) -> Result<(), RamFlashError> {
        let index = self.stats.reads + self.stats.writes + self.stats.erases - 1;
        if self.fail_call == Some(index) {
            return Err(RamFlashError::Injected);
        }
        Ok(())
    }

    /// Whether the write or erase just counted is dropped ([`RamFlash::drop_calls`]).
    fn dropped(&self) -> bool {
        self.drop_writes
            || self
                .drop_calls
                .contains(&(self.stats.writes + self.stats.erases - 1))
    }

    fn span(&mut self, offset: u32, len: usize, align: usize) -> Result<&mut [u8], RamFlashError> {
        let start = usize::try_from(offset).map_err(|_| RamFlashError::OutOfBounds)?;
        if !start.is_multiple_of(align) || !len.is_multiple_of(align) {
            return Err(RamFlashError::NotAligned);
        }
        let end = start.checked_add(len).ok_or(RamFlashError::OutOfBounds)?;
        self.bytes
            .as_mut()
            .get_mut(start..end)
            .ok_or(RamFlashError::OutOfBounds)
    }
}

impl<B> ErrorType for RamFlash<B> {
    type Error = RamFlashError;
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> ReadNorFlash for RamFlash<B> {
    const READ_SIZE: usize = FLASH_WORD;

    async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        self.stats.reads += 1;
        self.call()?;
        bytes.copy_from_slice(self.span(offset, bytes.len(), FLASH_WORD)?);
        Ok(())
    }

    fn capacity(&self) -> usize {
        self.bytes.as_ref().len()
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>> NorFlash for RamFlash<B> {
    const WRITE_SIZE: usize = FLASH_WORD;
    const ERASE_SIZE: usize = FLASH_SECTOR;

    async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        self.stats.writes += 1;
        self.call()?;
        let (fail, drop) = (self.fail_writes, self.dropped());
        let kept = self
            .cut_after
            .map_or(bytes.len(), |left| left.min(bytes.len()));
        let target = self.span(offset, bytes.len(), FLASH_WORD)?;
        if fail {
            return Err(RamFlashError::Injected);
        }
        if drop {
            return Ok(());
        }
        for (t, b) in target.iter_mut().zip(bytes).take(kept) {
            *t &= *b;
        }
        if let Some(left) = self.cut_after.as_mut() {
            *left -= kept;
        }
        if kept < bytes.len() {
            return Err(RamFlashError::Injected);
        }
        Ok(())
    }

    async fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        self.stats.erases += 1;
        self.call()?;
        let (fail, drop) = (self.fail_writes, self.dropped());
        let len = to.checked_sub(from).ok_or(RamFlashError::OutOfBounds)?;
        let len = usize::try_from(len).map_err(|_| RamFlashError::OutOfBounds)?;
        let kept = self.cut_after.map_or(len, |left| left.min(len));
        let target = self.span(from, len, FLASH_SECTOR)?;
        if fail {
            return Err(RamFlashError::Injected);
        }
        if drop {
            return Ok(());
        }
        target.iter_mut().take(kept).for_each(|b| *b = 0xFF);
        if let Some(left) = self.cut_after.as_mut() {
            *left -= kept;
        }
        if kept < len {
            return Err(RamFlashError::Injected);
        }
        Ok(())
    }
}

/// A write only clears bits, so writing a word again is sound (the neutralizing of a torn
/// item, `RecordMap`).
impl<B: AsRef<[u8]> + AsMut<[u8]>> MultiwriteNorFlash for RamFlash<B> {}
