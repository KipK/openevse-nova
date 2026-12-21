//! The controller voltage follows the effective grid voltage (change `m2-grid-voltage`,
//! design D3): the `$SV` value, its re-send while synced, the reference of the lost-reboot
//! voltage check and the loop breaker of that check.
//!
//! Ownership: the link owns all of it. The input is [`Link::set_voltage`], called by the
//! charger each turn; the output is the `$SV` frame and the reboot verdict on a `$GG` reply.
//! Everything except the input and the loop breaker is a fact of one controller boot
//! (`BootState`), reset on `$AB`, on a detected lost reboot and when the link goes down.
use super::{after, Link, Phase, VoltageCheck, MAX_VOLTAGE_MV, MIN_VOLTAGE_MV};

/// Known controller boot defaults of `m_Voltage` (`MV_FOR_L1`, `MV_FOR_L2`, and the 230 V
/// a build may set, design A4b). A `$SV` never carries one, so a controller back at its
/// default never matches the reference (safety review 0.3 H1).
const CONTROLLER_DEFAULTS_MV: [u32; 3] = [120_000, 230_000, 240_000];
/// A synced `$SV` comes at least this long after the previous `$SV` of the boot.
const RESEND_SPACING_MS: u64 = 30_000;
/// A synced `$SV` is due when the effective voltage is this far from the reference.
const RESEND_STEP_MV: u32 = 1000;
/// Synced `$SV` frames in a row without a final answer that end the re-sends until the
/// next resync (polls reset the link's failure count, so it would never go down).
const UNANSWERED_LIMIT: u8 = 3;
/// Two lost reboots reported by the voltage check alone within this time trip the breaker.
const BREAKER_WINDOW_MS: u64 = 60_000;
/// A synced `$SV` is taken at most this long after the matching `$GG` reply: the runtime
/// asks for the next frame right after feeding the bytes, so a later call means a stalled
/// turn, and the controller may have reset meanwhile (residual window of design D3).
pub(super) const WINDOW_MS: u64 = 50;

/// The value on the wire for an effective voltage: a controller default minus 1 mV. The
/// energy meter keeps the effective voltage; 1 mV is below every display and the re-send
/// step.
pub(super) fn sent_value(mv: u32) -> u32 {
    if CONTROLLER_DEFAULTS_MV.contains(&mv) {
        mv - 1
    } else {
        mv
    }
}

/// Voltage check loop breaker (safety review 0.3 M2): a controller that does not echo
/// `$SV` exactly would make every `$GG` look like a reboot. Lives until Nova restarts.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Breaker {
    /// The last lost reboot reported by the voltage check alone.
    last_detection_ms: Option<u64>,
    tripped: bool,
}

/// What a `$GG` voltage says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reading {
    /// The reference or the unresolved value: the controller kept what Nova sent.
    Matches,
    /// Another value while the check is on: the controller rebooted (or reset its voltage).
    Reboot,
    /// The check is off, or the controller reports no voltage.
    NoEvidence,
}

impl Link {
    /// The effective grid voltage, in mV, sent with `$SV` from the next resync on and, while
    /// synced, when it moved at least 1000 mV from the reference of the voltage check
    /// (change `m2-grid-voltage`, design D3). A value outside 80000..=480000 mV is ignored.
    /// Only the value in force when a `$SV` frame is taken is sent.
    pub fn set_voltage(&mut self, mv: u32) {
        if (MIN_VOLTAGE_MV..=MAX_VOLTAGE_MV).contains(&mv) {
            self.voltage_mv = mv;
        }
    }

    /// The value of a synced `$SV` due in this slot, if any: only right after a matching
    /// `$GG` reply (within `WINDOW_MS`, no boot report since), at least 30000 ms after the previous `$SV`, the unresolved value first.
    pub(super) fn voltage_resend(&self) -> Option<u32> {
        let b = &self.boot;
        let reply_ms = b.voltage_window?;
        if self.now_ms > after(reply_ms, WINDOW_MS)
            || b.boot_reported
            || self.phase != Phase::Synced
        {
            return None;
        }
        let VoltageCheck::Accepted {
            reference,
            unresolved,
        } = b.voltage
        else {
            return None;
        };
        let last_ms = b.voltage_sent_ms?;
        if self.now_ms < after(last_ms, RESEND_SPACING_MS) {
            return None;
        }
        match unresolved {
            Some(mv) => Some(mv),
            None => (self.voltage_mv.abs_diff(reference) >= RESEND_STEP_MV)
                .then(|| sent_value(self.voltage_mv)),
        }
    }

    /// A `$SV` frame was taken.
    pub(super) fn voltage_sent(&mut self) {
        self.boot.voltage_sent_ms = Some(self.now_ms);
    }

    /// Final answer to a `$SV` frame carrying `mv`: `$OK`, or `$NK` with its sequence id.
    pub(super) fn voltage_answered(&mut self, mv: u32, resync: bool, ok: bool) {
        if resync {
            self.boot.voltage = if ok && !self.voltage_breaker.tripped {
                VoltageCheck::Accepted {
                    reference: mv,
                    unresolved: None,
                }
            } else {
                VoltageCheck::Skipped
            };
            return;
        }
        self.boot.voltage_unanswered = 0;
        if let VoltageCheck::Accepted { .. } = self.boot.voltage {
            self.boot.voltage = if ok {
                VoltageCheck::Accepted {
                    reference: mv,
                    unresolved: None,
                }
            } else {
                VoltageCheck::Skipped
            };
        }
    }

    /// A synced `$SV` carrying `mv` ended without a final answer (timeout, bare `$NK`): the
    /// controller may or may not hold `mv`, so both values match until a final answer.
    pub(super) fn voltage_unanswered(&mut self, mv: u32) {
        let b = &mut self.boot;
        if let VoltageCheck::Accepted { reference, .. } = b.voltage {
            b.voltage_unanswered = b.voltage_unanswered.saturating_add(1);
            b.voltage = if b.voltage_unanswered >= UNANSWERED_LIMIT {
                VoltageCheck::Skipped
            } else {
                VoltageCheck::Accepted {
                    reference,
                    unresolved: Some(mv),
                }
            };
        }
    }

    /// Judges a `$GG` voltage (negative: unavailable) against the voltage check.
    pub(super) fn voltage_reading(&self, voltage_mv: i32) -> Reading {
        let VoltageCheck::Accepted {
            reference,
            unresolved,
        } = self.boot.voltage
        else {
            return Reading::NoEvidence;
        };
        match u32::try_from(voltage_mv) {
            Err(_) => Reading::NoEvidence,
            Ok(mv) if mv == reference || Some(mv) == unresolved => Reading::Matches,
            Ok(_) => Reading::Reboot,
        }
    }

    /// The voltage check alone reported a lost reboot: a second one within 60000 ms turns
    /// the check off for every later controller boot until Nova restarts.
    pub(super) fn voltage_detection(&mut self) {
        let now = self.now_ms;
        let breaker = &mut self.voltage_breaker;
        match breaker.last_detection_ms {
            Some(prev) if now.saturating_sub(prev) <= BREAKER_WINDOW_MS => {
                breaker.tripped = true;
                self.snapshot.voltage_check_disabled = true;
            }
            _ => breaker.last_detection_ms = Some(now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_default_is_sent_minus_one_millivolt() {
        assert_eq!(sent_value(120_000), 119_999);
        assert_eq!(sent_value(230_000), 229_999);
        assert_eq!(sent_value(240_000), 239_999);
        assert_eq!(sent_value(236_400), 236_400);
        assert_eq!(sent_value(MIN_VOLTAGE_MV), MIN_VOLTAGE_MV);
    }
}
