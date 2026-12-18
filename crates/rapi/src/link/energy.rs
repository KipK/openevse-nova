//! The on-request `$GU` read (change `m2-phases-energy-meter`, design D8).
//!
//! The link holds at most one read, from [`Link::request_energy_read`] until its answer is
//! taken with [`Link::take_energy_read`]. It is picked in the synced poll tier, after every
//! control, heartbeat, boot-lock and `$FF` command and every due poll, before the console, so
//! its worst delay to a control frame is one reply timeout. It is never picked while not
//! synced. A failed attempt goes back through `pick`: a control frame or a due poll goes
//! first, so two tries are never back to back. At most [`MAX_TRIES`] frames in all. Nothing else sends `$GU` but this read and the console.
//!
//! The import also needs a status reading observed after the answer (D7). The regular `$GS`
//! poll comes up to `status_ms` (5000 ms) later, the whole budget of the import, so the
//! caller asks for one with [`Link::request_status_soon`] once it has stamped the answer.
//! That `$GS` sits in the same tier as the read, never ahead of a control frame (unlike
//! [`Link::request_status_now`]), so the worst delay to a control frame stays one reply
//! timeout.
use super::ops::{Op, Poll};
use super::replies::BadPayload;
use super::{Link, Phase};
use crate::decode::{Reply, ReplyKind};
use crate::typed;

/// `$GU` frames sent for one request. Worst case before a result: two reply timeouts plus
/// the frames that go first, about 8 s, beyond the HTTP handler's 5000 ms bound; a late
/// answer is replaced by the next request.
const MAX_TRIES: u8 = 2;

/// Why an energy read gave no total.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnergyReadError {
    /// The link was not synced when the read was requested.
    LinkNotReady,
    /// A read is already pending (request only).
    Busy,
    /// No usable answer after the tries, or the link went down or the controller rebooted
    /// first.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    /// To be picked; `tries` frames were sent so far.
    Wanted {
        tries: u8,
    },
    InFlight {
        tries: u8,
    },
    /// Ended, not taken yet. A new request replaces it, so a caller that gave up and never
    /// took it cannot hold the slot.
    Done(Result<u32, EnergyReadError>),
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EnergyReadState(Option<Slot>);

impl Link {
    /// Asks for one `$GU` read. `Err(LinkNotReady)` at once when the link is not synced (no
    /// frame is sent), `Err(Busy)` while an earlier read is pending. After `Ok`, the answer
    /// comes from [`Link::take_energy_read`].
    pub fn request_energy_read(&mut self, now_ms: u64) -> Result<(), EnergyReadError> {
        self.advance_clock(now_ms);
        self.check_timers();
        if self.phase != Phase::Synced {
            return Err(EnergyReadError::LinkNotReady);
        }
        if matches!(
            self.energy_read.0,
            Some(Slot::Wanted { .. } | Slot::InFlight { .. })
        ) {
            return Err(EnergyReadError::Busy);
        }
        self.energy_read.0 = Some(Slot::Wanted { tries: 0 });
        Ok(())
    }

    /// The controller's lifetime total in Wh, or why there is none, once; `None` while the
    /// read is pending or none was requested.
    pub fn take_energy_read(&mut self) -> Option<Result<u32, EnergyReadError>> {
        match self.energy_read.0 {
            Some(Slot::Done(result)) => {
                self.energy_read.0 = None;
                Some(result)
            }
            _ => None,
        }
    }

    /// Asks for a `$GS` after every control, heartbeat, boot-lock and `$FF` frame and every due
    /// poll, so its reply is observed after `now_ms`. Ignored while not synced: the resync
    /// reads the state itself. Dropped once any `$GS` is sent, or once a state reading (`$GS`
    /// or `$AT`) is observed later than `now_ms`. Read only.
    pub fn request_status_soon(&mut self, now_ms: u64) {
        self.advance_clock(now_ms);
        if self.phase == Phase::Synced {
            self.status_soon = Some(self.now_ms);
        }
    }

    pub(super) fn status_soon_pick(&self) -> Option<Op> {
        (self.status_soon.is_some() && self.now_ms >= self.state_read_retry_at_ms)
            .then_some(Op::Poll(Poll::Status))
    }

    /// A state reading was observed now: one later than the request makes it needless.
    pub(super) fn status_soon_observed(&mut self) {
        if self.status_soon.is_some_and(|asked| self.now_ms > asked) {
            self.status_soon = None;
        }
    }

    pub(super) fn energy_pick(&self) -> Option<Op> {
        matches!(self.energy_read.0, Some(Slot::Wanted { .. })).then_some(Op::EnergyRead)
    }

    pub(super) fn energy_frame_picked(&mut self, op: Op) {
        if let (Op::EnergyRead, Some(Slot::Wanted { tries })) = (op, self.energy_read.0) {
            self.energy_read.0 = Some(Slot::InFlight {
                tries: tries.saturating_add(1),
            });
        }
    }

    /// The answer to the frame in flight. An unreadable `$OK` is a failed attempt (the
    /// caller counts it and retries); a `$NK` is final.
    pub(super) fn energy_replied(&mut self, reply: &Reply) -> Result<(), BadPayload> {
        if reply.kind != ReplyKind::Ok {
            self.energy_read.0 = Some(Slot::Done(Err(EnergyReadError::Failed)));
            return Ok(());
        }
        let energy = typed::energy(&reply.data).map_err(|_| BadPayload)?;
        self.energy_read.0 = Some(Slot::Done(Ok(energy.total_wh)));
        Ok(())
    }

    /// Timeout, bare `$NK` or unreadable answer: pick again, or give up after the tries.
    pub(super) fn energy_attempt_failed(&mut self) {
        if let Some(Slot::InFlight { tries }) = self.energy_read.0 {
            self.energy_read.0 = Some(if tries < MAX_TRIES {
                Slot::Wanted { tries }
            } else {
                Slot::Done(Err(EnergyReadError::Failed))
            });
        }
    }

    /// The link went down, the controller rebooted or was found unsupported.
    pub(super) fn energy_link_lost(&mut self) {
        if matches!(
            self.energy_read.0,
            Some(Slot::Wanted { .. } | Slot::InFlight { .. })
        ) {
            self.energy_read.0 = Some(Slot::Done(Err(EnergyReadError::Failed)));
        }
    }
}
