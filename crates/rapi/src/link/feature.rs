//! One-shot feature requests: `$FF` writes EEPROM on every call, so it is sent only after
//! a fresh `$GE` shows the feature in the other state, and after a failed attempt `$GE` is
//! read again before any re-send (design D5, spec "EEPROM-writing commands are
//! read-verified, never retried blindly").
//!
//! Ownership: the link holds at most one request. It ends with exactly one
//! [`LinkEvent::FeatureDone`]: on its own outcome, or `Failed` when the link goes down,
//! the controller reboots or is found unsupported (cancellation; the write may or may not
//! have happened, the next resync `$GE` tells).
use super::ops::Op;
use super::variant;
use super::{FeatureOutcome, Link, LinkEvent, Phase, Rejected, RequestId};
use crate::command::{Command, Feature};
use crate::frame::{encode, EncodeError, SeqId};

/// `$FF` attempts per request (spec: "at most 3 attempts in total").
const MAX_FEATURE_WRITES: u8 = 3;

#[derive(Clone, Copy, Debug)]
pub(crate) struct FeatureRequest {
    id: RequestId,
    feature: Feature,
    enabled: bool,
    /// Sync generation the request was accepted in; `$FF` only in that generation.
    generation: u32,
    /// `$FF` frames sent (answered or not).
    writes: u8,
    /// One of them was answered `$OK`: only then does an unchanged flag mean "not followed".
    acknowledged: bool,
    /// One of them was answered `$NK` with its sequence id.
    refused: bool,
    /// Set only by a `$GE` read of this request showing the other state; cleared by every
    /// `$FF` attempt, so each `$FF` follows its own `$GE`.
    write_due: bool,
}

impl Link {
    /// Ask the controller to enable or disable a feature (`$FF`). Refused without sending
    /// anything when the link is not synced, the variant's table (nearest known one for
    /// untested versions) does not have the feature, the feature is a safety check or the boot
    /// lock (installer commands), or another request is in progress. Completion is reported by [`LinkEvent::FeatureDone`].
    pub fn request_feature(
        &mut self,
        now_ms: u64,
        feature: Feature,
        enabled: bool,
    ) -> Result<RequestId, Rejected> {
        self.advance_clock(now_ms);
        self.check_timers();
        self.accept_feature(feature, enabled)
    }

    fn accept_feature(&mut self, feature: Feature, enabled: bool) -> Result<RequestId, Rejected> {
        match self.phase {
            Phase::Synced => {}
            Phase::Down => return Err(Rejected::LinkDown),
            Phase::Resync(_) => return Err(Rejected::NotSynced),
            Phase::Unsupported => return Err(Rejected::UnsupportedByController),
        }
        // The codec is the single authority on forbidden `$FF` forms.
        let cmd = Command::SetFeature { feature, enabled };
        if matches!(encode(&cmd, SeqId::FIRST), Err(EncodeError::Forbidden)) {
            return Err(Rejected::Forbidden);
        }
        if !variant::supports(self.snapshot.family(), feature) {
            return Err(Rejected::UnsupportedByController);
        }
        if self.feature.is_some() {
            return Err(Rejected::Busy);
        }
        let id = RequestId(self.next_request_id);
        self.next_request_id = self.next_request_id.wrapping_add(1);
        self.feature = Some(FeatureRequest {
            id,
            feature,
            enabled,
            generation: self.generation,
            writes: 0,
            acknowledged: false,
            refused: false,
            write_due: false,
        });
        Ok(id)
    }

    /// D4 priority 7: the request's next step, only in its own generation.
    pub(super) fn feature_op(&self) -> Option<Op> {
        let r = self.feature.filter(|r| r.generation == self.generation)?;
        Some(if r.write_due {
            Op::FeatureWrite(r.feature, r.enabled)
        } else {
            Op::FeatureRead
        })
    }

    pub(super) fn finish_feature(&mut self, outcome: FeatureOutcome) {
        if let Some(r) = self.feature.take() {
            self.emit(LinkEvent::FeatureDone { id: r.id, outcome });
        }
    }

    /// `$GE` read of the request: decide between done, give up and `$FF`.
    pub(super) fn feature_read(&mut self, flags: u16) {
        let Some(mut r) = self.feature else {
            return;
        };
        let shown = variant::feature_enabled(self.snapshot.family(), flags, r.feature);
        match shown {
            Some(state) if state == r.enabled => self.finish_feature(if r.writes == 0 {
                FeatureOutcome::AlreadySet
            } else {
                FeatureOutcome::Applied
            }),
            Some(_) if r.writes < MAX_FEATURE_WRITES => {
                r.write_due = true;
                self.feature = Some(r);
            }
            _ if r.acknowledged => self.finish_feature(FeatureOutcome::NotFollowed),
            _ => self.finish_feature(FeatureOutcome::Failed),
        }
    }

    /// `$FF` got `$OK` (`acknowledged`), timed out or got a bare `$NK`: verify with `$GE`
    /// before anything else (no blind retry).
    pub(super) fn feature_written(&mut self, acknowledged: bool) {
        if let Some(r) = self.feature.as_mut() {
            r.writes = r.writes.saturating_add(1);
            r.acknowledged |= acknowledged;
            r.write_due = false;
        }
    }

    /// `$FF` got `$NK` with its sequence id. Only the second one tells that the letter is not
    /// compiled in: a frame damaged on its way can pass the XOR and be refused as another
    /// command. After an `$OK`, which proves the letter, no refusal does.
    pub(super) fn feature_refused(&mut self) {
        if self.feature.is_some_and(|r| r.refused && !r.acknowledged) {
            self.finish_feature(FeatureOutcome::WriteRefused);
            return;
        }
        self.feature_written(false);
        if let Some(r) = self.feature.as_mut() {
            r.refused = true;
        }
    }
}
