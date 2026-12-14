//! The flash operations of an update, as a pure list (change `m1-ota`, design D6, D7).
//!
//! Sans-IO: nothing here touches flash. The firmware's `config` task runs the ops one at a time
//! through the flash owner, in the order [`Stepper`] gives (a due config write first, task 2.3),
//! and requests the restart when it says so.
//!
//! Per 4 KiB sector of the image: one erase, four 1 KiB writes, four 1 KiB read-backs (the last
//! sector only as many as it has bytes). The switch is a separate list ([`switch_ops`]), run after
//! every sector, so a cut anywhere in the slot ops leaves `otadata` untouched. A switch call that
//! fails is followed by a restore (erase the inactive `otadata` sector again, read it back blank);
//! if that fails too, the switch counts as done and the restart is requested at once.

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

    /// Number of ops in all (never zero: a plan holds at least one byte of image).
    pub fn op_count(&self) -> u32 {
        (self.sectors() - 1) * OPS_PER_SECTOR + 1 + 2 * self.chunks_in(self.sectors() - 1)
    }

    /// The `index`-th op, `None` past the end.
    pub fn op(&self, index: u32) -> Option<Op> {
        if index >= self.op_count() {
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

    /// Every op in order. For tests: the stepper takes them one at a time ([`OtaPlan::op`]).
    pub fn ops(&self) -> impl Iterator<Item = Op> + '_ {
        (0..self.op_count()).filter_map(|i| self.op(i))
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

/// The two calls that undo a failed switch (design D7, safety review 2.8 item 1): erase the
/// inactive `otadata` sector again, then read its entry back, which must be all 0xFF.
fn restore_ops(switch: [Op; 3]) -> [Op; 2] {
    let [erase, _, read_back] = switch;
    [erase, read_back]
}

/// From the switch's read-back to the unconditional restart request (design D2, safety re-pass
/// S2): the HTTP side's restart token normally requests it sooner, this one does not depend on it.
pub const RESTART_AFTER_SWITCH_MS: u64 = 3000;

/// What the `config` task runs next while an update is in progress (design D6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// A configuration `Op` is due: run it (`poll_write`, the store, `done`) before any flash
    /// call of the update, then ask again.
    Config,
    /// Run this call on the target slot, then report it with [`Stepper::done`].
    Slot(Op),
    /// Run this call of the switch on `otadata`, then report it with [`Stepper::done`]. The
    /// restart is held (`OTADATA_REWRITE`) from the erase through the read-back, and through the
    /// restore if a call fails.
    Switch(Op),
    /// Run this call of the restore after a failed switch call, then report it with
    /// [`Stepper::done`]: the erase of the inactive `otadata` sector again, then the read-back of
    /// its entry, `ok` only if every byte is 0xFF (the sector is blank: "untouched" for the
    /// bootloader). Held like the switch.
    Restore(Op),
    /// Request the restart now ([`RESTART_AFTER_SWITCH_MS`] after the switch), whether or not
    /// the restart token already did. Given once.
    RequestRestart,
    /// Nothing of the update to run. Wait for a wake (a sector fed, the switch begun, a config
    /// deadline, a new snapshot) or until `wake_at_ms`.
    Idle { wake_at_ms: Option<u64> },
}

/// The outcome of one reported call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// More calls follow for the sector or the switch.
    Continue,
    /// The sector fed last is erased, written and read back: its buffer goes back to the HTTP
    /// side. After the last sector, [`Stepper::begin_switch`] is accepted.
    SectorDone,
    /// The switch entry was read back: the restart deadline runs from now.
    Switched,
    /// A switch call failed (a flash error or a read-back mismatch) after the erase began: the
    /// inactive sector may hold a CRC-good entry for the new image. The restore follows
    /// ([`Action::Restore`]); the update latch stays `Switched` and nothing is answered yet.
    Restoring,
    /// The restore read the inactive entry back blank: `otadata` selects what it did before the
    /// switch. Nothing switched: release the update latch (`Switching::restored`), answer 503
    /// `storage_error`, no restart.
    Restored,
    /// The restore failed: a later restart might boot the new image at an unplanned moment (the
    /// option C that design D5 rejects). Treated as switched: the latch stays `Switched` and the
    /// restart is requested at once (the next [`Stepper::next`] gives
    /// [`Action::RequestRestart`]); answer 503 `storage_error`.
    Unrestored,
    /// A slot call failed (a flash error or a read-back mismatch): the update ends with nothing
    /// more flashed and nothing switched.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepError {
    /// Not now: a sector or a call is still in progress, the image is not fully written, the
    /// switch has begun, or the update failed.
    NotReady,
    /// The sector fed is not the next one of the plan (offset or length).
    Mismatch,
    /// `done` without a call in flight.
    NothingInFlight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Slot ops `[next, ready)` may run; `ready` is the end of the sectors fed.
    Slot {
        next: u32,
        ready: u32,
    },
    /// Every sector is written and read back; waiting for [`Stepper::begin_switch`].
    Written,
    Switch {
        ops: [Op; 3],
        next: usize,
    },
    /// A switch call failed: re-erase the inactive sector and check it blank.
    Restore {
        ops: [Op; 2],
        next: usize,
    },
    Switched {
        deadline_ms: u64,
        restart_requested: bool,
    },
    Failed,
}

/// The scheduling of one update's flash calls against configuration stores (design D6), sans-IO.
///
/// The `config` task owns it, from the first sector to the restart. Before each [`next`](Self::next)
/// it observes the latest snapshot (so an Off made during the call that just ended is in the
/// manager), and passes `config_due` = the manager's `next_deadline_ms() <= now`. A due config
/// `Op` is then always returned before the next flash call of the update, so an Off waits for at
/// most the one call in flight (D6; m1-config D6 "operation in flight, at most one").
///
/// The stepper holds no time source and no flash: the D7 spacing and turn wait are in the flash
/// owner. Cancellation: dropping it before the switch abandons the update (an upload abort); the
/// call in flight has already run to completion, since the caller is sequential. Once
/// [`begin_switch`](Self::begin_switch) is accepted it must be run to [`Progress::Switched`],
/// [`Progress::Restored`] or [`Progress::Unrestored`], whatever the HTTP side does: only those
/// leave `otadata` in a known state. Reboot: nothing is kept; the partly written slot is harmless
/// while `otadata` is untouched (D7).
#[derive(Clone, Debug)]
pub struct Stepper {
    plan: OtaPlan,
    phase: Phase,
    in_flight: bool,
}

impl Stepper {
    pub fn new(plan: OtaPlan) -> Self {
        Stepper {
            plan,
            phase: Phase::Slot { next: 0, ready: 0 },
            in_flight: false,
        }
    }

    /// The HTTP side buffered the next sector: `offset` (flash) and `len` bytes of image data.
    /// Accepted only once the previous sector is done, and only for the plan's next sector.
    pub fn feed(&mut self, offset: u32, len: u32) -> Result<(), StepError> {
        let Phase::Slot { next, ready } = self.phase else {
            return Err(StepError::NotReady);
        };
        if self.in_flight || next != ready {
            return Err(StepError::NotReady);
        }
        let sector = next / OPS_PER_SECTOR;
        let first = sector * SECTOR;
        let expected = self.plan.image_len.saturating_sub(first).min(SECTOR);
        if sector >= self.plan.sectors() || offset != self.plan.target + first || len != expected {
            return Err(StepError::Mismatch);
        }
        let ready = next
            .saturating_add(OPS_PER_SECTOR)
            .min(self.plan.op_count());
        self.phase = Phase::Slot { next, ready };
        Ok(())
    }

    /// The image is complete and passed its final checks (the parser's verdict, the D5 check):
    /// run the three calls of [`switch_ops`]. Accepted only after the last sector is done.
    pub fn begin_switch(&mut self, ops: [Op; 3]) -> Result<(), StepError> {
        if self.phase != Phase::Written || self.in_flight {
            return Err(StepError::NotReady);
        }
        self.phase = Phase::Switch { ops, next: 0 };
        Ok(())
    }

    /// What to run now. `config_due`: a configuration `Op` is due (see the type's doc).
    pub fn next(&mut self, now_ms: u64, config_due: bool) -> Action {
        if self.in_flight {
            // The caller is sequential: a call is reported before the next is asked for.
            return Action::Idle { wake_at_ms: None };
        }
        if let Phase::Switched {
            deadline_ms,
            restart_requested,
        } = &mut self.phase
        {
            let deadline = *deadline_ms;
            // First: a request is only a signal, so it delays no store, while a store first
            // would push the request back by up to one store.
            if !*restart_requested && now_ms >= deadline {
                *restart_requested = true;
                return Action::RequestRestart;
            }
            if config_due {
                return Action::Config;
            }
            let wake_at_ms = (!*restart_requested).then_some(deadline);
            return Action::Idle { wake_at_ms };
        }
        if config_due {
            return Action::Config;
        }
        let call = match self.phase {
            Phase::Slot { next, ready } if next < ready => self.plan.op(next).map(Action::Slot),
            Phase::Switch { ops, next } => ops.get(next).copied().map(Action::Switch),
            Phase::Restore { ops, next } => ops.get(next).copied().map(Action::Restore),
            _ => return Action::Idle { wake_at_ms: None },
        };
        match call {
            Some(action) => {
                self.in_flight = true;
                action
            }
            // Unreachable: `ready` never passes the plan's length, `next` never the ops' count.
            None => {
                self.phase = Phase::Failed;
                Action::Idle { wake_at_ms: None }
            }
        }
    }

    /// The result of the call [`next`](Self::next) gave: `ok` is false on a flash error or a
    /// read-back that differs from the data (all 0xFF for a [`Action::Restore`] read-back).
    pub fn done(&mut self, now_ms: u64, ok: bool) -> Result<Progress, StepError> {
        if !self.in_flight {
            return Err(StepError::NothingInFlight);
        }
        self.in_flight = false;
        if !ok {
            return Ok(self.call_failed(now_ms));
        }
        Ok(match self.phase {
            Phase::Slot { next, ready } => {
                let next = next + 1;
                self.phase = if next >= self.plan.op_count() {
                    Phase::Written
                } else {
                    Phase::Slot { next, ready }
                };
                if next < ready {
                    Progress::Continue
                } else {
                    Progress::SectorDone
                }
            }
            Phase::Switch { ops, next } => {
                if next + 1 < ops.len() {
                    self.phase = Phase::Switch {
                        ops,
                        next: next + 1,
                    };
                    Progress::Continue
                } else {
                    self.switched(now_ms.saturating_add(RESTART_AFTER_SWITCH_MS));
                    Progress::Switched
                }
            }
            Phase::Restore { ops, next } => {
                if next + 1 < ops.len() {
                    self.phase = Phase::Restore {
                        ops,
                        next: next + 1,
                    };
                    Progress::Continue
                } else {
                    self.phase = Phase::Failed;
                    Progress::Restored
                }
            }
            // `in_flight` is only set in the three phases above.
            Phase::Written | Phase::Switched { .. } | Phase::Failed => Progress::Failed,
        })
    }

    /// A call failed. Once the switch erase has begun the inactive sector is in doubt: restore
    /// it, and if the restore fails too, count the switch as done and restart at once, so the new
    /// image never boots later at an unplanned moment (design D7, safety review 2.8 item 1).
    fn call_failed(&mut self, now_ms: u64) -> Progress {
        match self.phase {
            Phase::Switch { ops, .. } => {
                self.phase = Phase::Restore {
                    ops: restore_ops(ops),
                    next: 0,
                };
                Progress::Restoring
            }
            Phase::Restore { .. } => {
                self.switched(now_ms);
                Progress::Unrestored
            }
            Phase::Slot { .. } | Phase::Written | Phase::Switched { .. } | Phase::Failed => {
                self.phase = Phase::Failed;
                Progress::Failed
            }
        }
    }

    fn switched(&mut self, deadline_ms: u64) {
        self.phase = Phase::Switched {
            deadline_ms,
            restart_requested: false,
        };
    }

    /// Every sector is written and read back, and the switch has not begun.
    pub fn is_written(&self) -> bool {
        self.phase == Phase::Written
    }

    /// When the restart is requested unconditionally, once switched (or the restore failed).
    pub fn restart_deadline_ms(&self) -> Option<u64> {
        match self.phase {
            Phase::Switched { deadline_ms, .. } => Some(deadline_ms),
            _ => None,
        }
    }

    pub fn is_failed(&self) -> bool {
        self.phase == Phase::Failed
    }
}
