//! The flash operations of an update, as a pure list (change `m1-ota`, design D6, D7).
//!
//! Sans-IO: nothing here touches flash. The firmware's `config` task runs the ops one at a time
//! through the flash owner; the scheduling between them (a due config write first) is the
//! stepper of task 2.3, built on top of this list.
//!
//! Per 4 KiB sector of the image: one erase, four 1 KiB writes, four 1 KiB read-backs (the last
//! sector only as many as it has bytes). The switch is a separate list ([`switch_ops`]), run after
//! every sector, so a cut anywhere in the slot ops leaves `otadata` untouched.

use crate::otadata::OtaLayout;
use crate::{FLASH_SECTOR, FLASH_WORD};

/// Bytes of one write or read-back call.
pub const CHUNK: u32 = 1024;
const SECTOR: u32 = FLASH_SECTOR as u32;
const CHUNKS_PER_SECTOR: u32 = SECTOR / CHUNK;
/// Ops of a full sector: the erase, the writes, the read-backs.
pub const OPS_PER_SECTOR: u32 = 1 + 2 * CHUNKS_PER_SECTOR;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    Erase,
    Write,
    ReadBack,
}

/// One flash call. An erase covers `len` = 4096 bytes. Writes and read-backs of the slot are
/// `CHUNK` bytes, the last one rounded up to the flash word (the caller pads with 0xFF).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    pub kind: OpKind,
    pub offset: u32,
    pub len: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanError {
    /// The slot index is not in the table.
    NoSuchSlot,
    /// The target is the running image's slot.
    RunningSlot,
    /// An empty image, or one larger than the slot (413 `image_too_large` first).
    BadLength,
}

/// The ops that write an image of `image_len` bytes into one app slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OtaPlan {
    target: u32,
    image_len: u32,
}

impl OtaPlan {
    /// `running` is the flash offset of the slot the unit runs from.
    pub fn new(
        layout: &OtaLayout,
        target_slot: usize,
        running: u32,
        image_len: u32,
    ) -> Result<Self, PlanError> {
        let (target, size) = layout.slot(target_slot).ok_or(PlanError::NoSuchSlot)?;
        if target == running {
            return Err(PlanError::RunningSlot);
        }
        if image_len == 0 || image_len > size {
            return Err(PlanError::BadLength);
        }
        Ok(OtaPlan { target, image_len })
    }

    /// Sectors the image covers: one erase each.
    pub fn sectors(&self) -> u32 {
        self.image_len.div_ceil(SECTOR)
    }

    /// The flash range the plan may touch: `[target, target + round_up(image_len, 4096))`.
    pub fn range(&self) -> core::ops::Range<u32> {
        self.target..self.target + self.sectors() * SECTOR
    }

    fn chunks_in(&self, sector: u32) -> u32 {
        let left = self.image_len - sector * SECTOR;
        left.min(SECTOR).div_ceil(CHUNK)
    }

    /// Number of ops in all.
    pub fn len(&self) -> u32 {
        (self.sectors() - 1) * OPS_PER_SECTOR + 1 + 2 * self.chunks_in(self.sectors() - 1)
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// The `index`-th op, `None` past the end.
    pub fn op(&self, index: u32) -> Option<Op> {
        if index >= self.len() {
            return None;
        }
        let sector = index / OPS_PER_SECTOR;
        let within = index % OPS_PER_SECTOR;
        let base = self.target + sector * SECTOR;
        if within == 0 {
            return Some(Op {
                kind: OpKind::Erase,
                offset: base,
                len: SECTOR,
            });
        }
        let chunks = self.chunks_in(sector);
        let (kind, chunk) = if within <= chunks {
            (OpKind::Write, within - 1)
        } else {
            (OpKind::ReadBack, within - 1 - chunks)
        };
        let offset = base + chunk * CHUNK;
        let image_left = self.image_len - (sector * SECTOR + chunk * CHUNK);
        let len = image_left.min(CHUNK).next_multiple_of(FLASH_WORD as u32);
        Some(Op { kind, offset, len })
    }

    pub fn ops(&self) -> impl Iterator<Item = Op> + '_ {
        (0..self.len()).filter_map(|i| self.op(i))
    }
}

/// The three ops of the switch: erase the inactive `otadata` sector, write the 32-byte entry,
/// read it back. `sector` comes from [`crate::switch_entry`].
pub fn switch_ops(layout: &OtaLayout, sector: usize, entry_len: u32) -> [Op; 3] {
    let offset = layout.entry_offset(sector);
    [
        Op {
            kind: OpKind::Erase,
            offset,
            len: SECTOR,
        },
        Op {
            kind: OpKind::Write,
            offset,
            len: entry_len,
        },
        Op {
            kind: OpKind::ReadBack,
            offset,
            len: entry_len,
        },
    ]
}
