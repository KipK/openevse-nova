//! Installer-only controller commands (change `m1-api-v1`, design D13).
//!
//! They persist to the controller EEPROM or restore its EEPROM maximum, so they must never
//! run unauthenticated. Encoding one consumes an [`InstallerGrant`], which only the API auth
//! module can create (the compiler enforces it: see the grant's docs).
//!
//! Only rapi encodes them. An encoded [`Frame`] is `Clone` and would outlive its grant, so
//! the future `Link::submit_installer` takes the command and the grant and encodes at send
//! time (design D13).

use crate::frame::{frame_with, EncodeError, Frame, SeqId};
use core::fmt::Write;

/// Commands that need a live installer session. [`crate::Command`] has none of them, in
/// any build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallerCommand {
    /// `$SC n`: persists to EEPROM on every call. 6..=255 A.
    SetCurrentPersistent(u8),
    /// `$SC n M`: write-once hardware maximum. 6..=255 A.
    SetHardwareMax(u8),
    /// `$SY 165`: acknowledge a missed heartbeat pulse. It restores the EEPROM maximum
    /// current until the next `$SC`, which breaks min-combined caps, so the link never needs
    /// it (change `m1-rapi-link-and-constraints`, design D7).
    HeartbeatAck,
}

/// Permission to encode one [`InstallerCommand`] until `expires_ms` (monotonic ms).
///
/// It cannot be copied, cloned, defaulted, deserialised or built from a struct literal, and
/// its only constructor is `unsafe`. The workspace denies the unsafe-code lint in every target,
/// doctests included, and allows it only in the API auth module (and one rapi unit-test
/// helper), so no other code can create one (`tests/unsafe_policy.rs` checks the policy):
///
/// ```compile_fail,E0133
/// let grant = rapi::InstallerGrant::new(u64::MAX);
/// ```
///
/// ```compile_fail
/// let grant = unsafe { rapi::InstallerGrant::new(u64::MAX) };
/// ```
///
/// ```compile_fail,E0451
/// let grant = rapi::InstallerGrant { expires_ms: u64::MAX };
/// ```
///
/// ```compile_fail,E0599
/// fn twice(grant: rapi::InstallerGrant) -> (rapi::InstallerGrant, rapi::InstallerGrant) {
///     (grant.clone(), grant)
/// }
/// ```
#[derive(Debug)]
pub struct InstallerGrant {
    expires_ms: u64,
}

impl InstallerGrant {
    /// A grant valid while `now_ms < expires_ms`.
    ///
    /// # Safety
    ///
    /// The caller has verified a live installer session, and `expires_ms` is at most 10000 ms
    /// after the time of that check. Nothing memory-related depends on it: `unsafe` is used so
    /// that the unsafe-code lint confines the call sites (design D13).
    #[allow(unsafe_code)]
    pub unsafe fn new(expires_ms: u64) -> Self {
        Self { expires_ms }
    }

    /// The monotonic time (ms) from which the grant is refused.
    pub fn expires_ms(&self) -> u64 {
        self.expires_ms
    }
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "first caller is Link::submit_installer (design D13)"
    )
)]
impl InstallerCommand {
    /// Encodes `$<cmd> <args> :SS^XK\r`, consuming `grant`. An expired grant gives
    /// [`EncodeError::GrantExpired`] and no frame. Crate-private: encode at send time only.
    pub(crate) fn encode(
        self,
        seq: SeqId,
        grant: InstallerGrant,
        now_ms: u64,
    ) -> Result<Frame, EncodeError> {
        if now_ms >= grant.expires_ms {
            return Err(EncodeError::GrantExpired);
        }
        frame_with(seq, |out| self.write_body(out))
    }

    fn write_body(self, out: &mut heapless::String<64>) -> Result<(), EncodeError> {
        let r = match self {
            InstallerCommand::SetCurrentPersistent(a) | InstallerCommand::SetHardwareMax(a)
                if a < 6 =>
            {
                return Err(EncodeError::InvalidArgument)
            }
            InstallerCommand::SetCurrentPersistent(a) => write!(out, "SC {a}"),
            InstallerCommand::SetHardwareMax(a) => write!(out, "SC {a} M"),
            InstallerCommand::HeartbeatAck => out.write_str("SY 165"),
        };
        r.map_err(|_| EncodeError::FrameTooLong)
    }
}

/// The only grant source for rapi's own unit tests; integration tests and examples cannot
/// see it.
#[cfg(test)]
#[allow(unsafe_code)]
pub(crate) fn test_grant(expires_ms: u64) -> InstallerGrant {
    // SAFETY: test-only; no session exists in rapi's unit tests.
    unsafe { InstallerGrant::new(expires_ms) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seq(n: u8) -> SeqId {
        SeqId::new(n).unwrap()
    }

    fn encode(cmd: InstallerCommand, s: u8) -> Result<Frame, EncodeError> {
        cmd.encode(seq(s), test_grant(1_000), 999)
    }

    #[test]
    fn persistent_current_and_hardware_max_encode_with_a_live_grant() {
        let f = encode(InstallerCommand::SetHardwareMax(32), 1).unwrap();
        assert!(f.as_bytes().starts_with(b"$SC 32 M :01^"));
        let f = encode(InstallerCommand::SetCurrentPersistent(16), 1).unwrap();
        assert!(f.as_bytes().starts_with(b"$SC 16 :01^"));
    }

    /// Golden frame from `tests/golden/source/v9.0/heartbeat.rapi` (Nova -> EVSE at 57848).
    #[test]
    fn heartbeat_ack_matches_the_golden_frame() {
        let f = encode(InstallerCommand::HeartbeatAck, 0x35).unwrap();
        assert_eq!(f.as_bytes(), b"$SY 165 :35^20\r");
        let f = encode(InstallerCommand::HeartbeatAck, 1).unwrap();
        assert!(f.as_bytes().starts_with(b"$SY 165 :01^"));
    }

    #[test]
    fn currents_below_6_a_are_invalid() {
        for a in 0..6 {
            for cmd in [
                InstallerCommand::SetCurrentPersistent(a),
                InstallerCommand::SetHardwareMax(a),
            ] {
                assert_eq!(encode(cmd, 1), Err(EncodeError::InvalidArgument));
            }
        }
        assert!(encode(InstallerCommand::SetCurrentPersistent(255), 1).is_ok());
    }

    #[test]
    fn scenario_expired_grant() {
        for now_ms in [1_000, 1_001, u64::MAX] {
            assert_eq!(
                InstallerCommand::SetHardwareMax(32).encode(seq(1), test_grant(1_000), now_ms),
                Err(EncodeError::GrantExpired)
            );
        }
        assert_eq!(
            InstallerCommand::HeartbeatAck.encode(seq(1), test_grant(0), 0),
            Err(EncodeError::GrantExpired)
        );
    }
}
