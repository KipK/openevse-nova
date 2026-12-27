//! Installer-only controller commands (change `m1-api-v1`, design D13).
//!
//! They persist to the controller EEPROM or restore its EEPROM maximum, so they must never
//! run unauthenticated. Encoding one consumes an [`InstallerGrant`], which only the API auth
//! module can create (the compiler enforces it: see the grant's docs).
//!
//! Only rapi encodes them. An encoded [`Frame`] is `Clone` and would outlive its grant, so
//! [`Link::submit_installer`](crate::link::Link::submit_installer) takes the command and the grant
//! and encodes at send time (design D13). It carries only some of them, and what it needs to know of
//! each one is here: the value it asks for, where it can be sent, and the fault it can end.

use crate::frame::{frame_with, EncodeError, Frame, SeqId};
use crate::link::Snapshot;
use crate::typed::Variant;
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
    /// `$FF P 0|1`: the controller reads the rating of the cable (PP) and keeps its current under
    /// it. Kept in EEPROM, applied at once (change `m3-cable-current-detection`, D1).
    SetCableDetection(bool),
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
    /// The caller has verified a live installer session, or a page of the command that the installer
    /// opened, and `expires_ms` is at most 10000 ms after the time of that check. Nothing
    /// memory-related depends on it: `unsafe` is used so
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

impl InstallerCommand {
    /// Whether `snapshot` shows the value that this command asks for; `None` when it does not tell
    /// (not read yet, or a command that sets nothing readable). It says "already set" before the
    /// write, and what became of it after (change `m3-cable-current-detection`, D8).
    pub fn shown_by(self, snapshot: &Snapshot) -> Option<bool> {
        match self {
            InstallerCommand::SetCableDetection(on) => {
                snapshot.cable_detection().map(|shown| shown == on)
            }
            InstallerCommand::SetCurrentPersistent(_)
            | InstallerCommand::SetHardwareMax(_)
            | InstallerCommand::HeartbeatAck => None,
        }
    }

    /// Whether a controller of this version can take the command. The link carries no command that
    /// is offered nowhere.
    pub fn offered_on(self, variant: &Variant) -> bool {
        match self {
            // `P` exists on 9.0 only; bit 0x0040 is another setting on 8.2.
            InstallerCommand::SetCableDetection(_) => {
                matches!(variant, Variant::Known { generation: 9, .. })
            }
            InstallerCommand::SetCurrentPersistent(_)
            | InstallerCommand::SetHardwareMax(_)
            | InstallerCommand::HeartbeatAck => false,
        }
    }

    /// Whether the link carries this command at all.
    pub(crate) fn carried(self) -> bool {
        matches!(self, InstallerCommand::SetCableDetection(_))
    }

    /// Whether `state`, with the boot lock shown or not, can be the fault of the setting that this
    /// command turns off: the command is then the way out of it, and is accepted although the state
    /// does not tell if a vehicle is there (change `m3-cable-current-detection`, D7). The relay is
    /// open in every state listed here.
    pub(crate) fn ends_own_fault(self, state: u8, boot_locked: bool) -> bool {
        match self {
            // A cable input shorted at start: 0x0F, then what Nova writes over it, 0xFE by `$FS`
            // and 0x00 by `$FE`. Not 0x10 (no rating), which unplugging ends.
            InstallerCommand::SetCableDetection(false) => match state {
                0x0F | 0x00 => true,
                0xFE => boot_locked,
                _ => false,
            },
            InstallerCommand::SetCableDetection(true)
            | InstallerCommand::SetCurrentPersistent(_)
            | InstallerCommand::SetHardwareMax(_)
            | InstallerCommand::HeartbeatAck => false,
        }
    }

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
            InstallerCommand::SetCableDetection(on) => write!(out, "FF P {}", u8::from(on)),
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

    /// `$FF P 1 :44^5F` is in `tests/golden/source/v8.2/errors.rapi`.
    #[test]
    fn cable_detection_matches_the_golden_frame() {
        let f = encode(InstallerCommand::SetCableDetection(true), 0x44).unwrap();
        assert_eq!(f.as_bytes(), b"$FF P 1 :44^5F\r");
        let f = encode(InstallerCommand::SetCableDetection(false), 0x44).unwrap();
        assert_eq!(f.as_bytes(), b"$FF P 0 :44^5E\r");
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
        for on in [false, true] {
            assert_eq!(
                InstallerCommand::SetCableDetection(on).encode(seq(1), test_grant(1_000), 1_000),
                Err(EncodeError::GrantExpired)
            );
        }
        assert_eq!(
            InstallerCommand::HeartbeatAck.encode(seq(1), test_grant(0), 0),
            Err(EncodeError::GrantExpired)
        );
    }
}
