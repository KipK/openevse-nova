//! Installer-only controller commands (change `m1-api-v1`, design D13).
//!
//! They persist to the controller EEPROM or restore its EEPROM maximum, so they must never
//! run unauthenticated. Encoding one consumes an [`InstallerGrant`], which only the API auth
//! module can create (the compiler enforces it: see the grant's docs).
//!
//! Only rapi encodes them. An encoded [`Frame`] is `Clone` and would outlive its grant, so
//! [`Link::submit_installer`](crate::link::Link::submit_installer) takes the command and the grant
//! and encodes at send time (design D13). What the link needs to know of each command is here: the
//! value it asks for and the reading that shows it, where it can be sent, and the fault it can end.

use crate::frame::{frame_with, EncodeError, Frame, SeqId};
use crate::link::variant::{self, Family};
use crate::link::{is_plugged, Poll, SafetyCheck, Snapshot, ValueReading};
use crate::typed::Variant;
use core::fmt::Write;

/// The least current of a controller.
pub(crate) const MIN_CURRENT_A: u8 = 6;
/// What `$GC` reads for a hardware maximum that was never written (D11).
pub(crate) const HARDWARE_MAX_UNSET_A: u8 = 80;

/// Mains connection of the controller, North American names: 120 V, or 208 V to 240 V.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceLevel {
    L1,
    L2,
}

/// Backlight of the controller's own display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayType {
    Monochrome,
    Colour,
}

/// Commands that need an installer grant. [`crate::Command`] has none of them, in any build. All but
/// `HeartbeatAck` and `RestartController` write the EEPROM of the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallerCommand {
    /// `$SC n`: the maximum that the controller keeps for its service level, applied at once. 6 A at
    /// least.
    SetCurrentPersistent(u8),
    /// `$SC n M`: write-once hardware maximum. 6 A at least.
    SetHardwareMax(u8),
    /// `$SY 165`: acknowledge a missed heartbeat pulse. It restores the EEPROM maximum
    /// current until the next `$SC`, which breaks min-combined caps, so the link never carries
    /// it (change `m1-rapi-link-and-constraints`, design D7).
    HeartbeatAck,
    /// `$FF P 0|1`: the controller reads the rating of the cable (PP) and keeps its current under
    /// it. Applied at once (change `m3-cable-current-detection`, D1).
    SetCableDetection(bool),
    /// `$FF <letter> 0|1`, boot lock included (change `m3-controller-installer-tools`, D4).
    SetSafetyCheck(SafetyCheck, bool),
    /// `$SL 1|2`: ends the automatic detection, and applies at once the maximum kept for this level.
    /// There is no command for `$SL A`, which turns the detection on.
    SetServiceLevel(ServiceLevel),
    /// `$SA scale offset`: two signed 16-bit numbers for the controller, which cuts a larger one
    /// without a word. So a larger one is not encoded.
    SetCalibration { scale: i32, offset_ma: i32 },
    /// `$S0 0|1`.
    SetDisplayType(DisplayType),
    /// `$FC`: also zeroes the energy total of the controller, which Nova does not use.
    ResetFaultCounters,
    /// `$FR`, never answered: the controller reports its start (D13).
    RestartController,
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
        let flags = snapshot.settings.map(|s| s.value.flags);
        match self {
            InstallerCommand::SetCableDetection(on) => {
                snapshot.cable_detection().map(|shown| shown == on)
            }
            // The flag, not `Snapshot::check_state`, which is unknown on an unknown build (D4).
            InstallerCommand::SetSafetyCheck(check, on) => {
                let build = snapshot.settings_variant?;
                variant::feature_enabled(Family::of(&build), flags?, check.feature())
                    .map(|shown| shown == on)
            }
            // A level found by detection is not one that was set (D3).
            InstallerCommand::SetServiceLevel(level) => {
                let level = match level {
                    ServiceLevel::L1 => 1,
                    ServiceLevel::L2 => 2,
                };
                flags.map(|f| {
                    variant::service_level(f) == level && !variant::service_level_detected(f)
                })
            }
            InstallerCommand::SetDisplayType(display) => flags
                .map(|f| variant::monochrome_display(f) == (display == DisplayType::Monochrome)),
            InstallerCommand::SetCurrentPersistent(a) => {
                // With a vehicle, `$GC` may give the rating of its cable instead.
                let state = snapshot.state.map(|s| s.value);
                let clamped = snapshot.pp_auto_ampacity_active() && is_plugged(state);
                let range = snapshot.current_range.filter(|_| !clamped)?;
                Some(range.value.max_a == a)
            }
            InstallerCommand::SetHardwareMax(a) => {
                snapshot.hardware_max_a().map(|shown| shown == a)
            }
            InstallerCommand::SetCalibration { scale, offset_ma } => {
                snapshot.calibration.map(|c| {
                    (i32::from(c.value.scale), i32::from(c.value.offset_ma)) == (scale, offset_ma)
                })
            }
            InstallerCommand::ResetFaultCounters => snapshot.fault_counters.map(|c| {
                let c = c.value;
                (c.gfi_trips, c.no_ground_trips, c.stuck_relay_trips) == (0, 0, 0)
            }),
            InstallerCommand::HeartbeatAck | InstallerCommand::RestartController => None,
        }
    }

    /// What reads the value again, for "already set" (D12). For the restart, the setting that it is
    /// judged on.
    pub(crate) fn reading(self) -> ValueReading {
        match self {
            InstallerCommand::SetCurrentPersistent(_) | InstallerCommand::SetHardwareMax(_) => {
                ValueReading::Polled(Poll::CurrentRange)
            }
            InstallerCommand::SetCalibration { .. } => ValueReading::Polled(Poll::Calibration),
            InstallerCommand::ResetFaultCounters => ValueReading::Polled(Poll::FaultCounters),
            InstallerCommand::HeartbeatAck
            | InstallerCommand::SetCableDetection(_)
            | InstallerCommand::SetSafetyCheck(..)
            | InstallerCommand::SetServiceLevel(_)
            | InstallerCommand::SetDisplayType(_)
            | InstallerCommand::RestartController => ValueReading::Settings,
        }
    }

    /// Whether the controller of `snapshot` can take the command: its page shows the setting as
    /// changeable, or not, by the same answer.
    pub fn offered_by(self, snapshot: &Snapshot) -> bool {
        let variant = snapshot.variant();
        let v9 = matches!(
            variant,
            Variant::Known {
                generation: 9..,
                ..
            }
        );
        match self {
            // `P` exists from 9.0 on; bit 0x0040 is another setting on 8.2.
            InstallerCommand::SetCableDetection(_) => v9,
            InstallerCommand::ResetFaultCounters => v9,
            InstallerCommand::SetSafetyCheck(check, _) => {
                variant::supports(Family::of(&variant), check.feature())
            }
            // The value of one never set (D11).
            InstallerCommand::SetHardwareMax(_) => {
                snapshot.hardware_max_a() == Some(HARDWARE_MAX_UNSET_A)
            }
            InstallerCommand::SetCalibration { .. } => snapshot.calibration.is_some(),
            InstallerCommand::SetCurrentPersistent(_)
            | InstallerCommand::SetServiceLevel(_)
            | InstallerCommand::SetDisplayType(_)
            | InstallerCommand::RestartController => true,
            InstallerCommand::HeartbeatAck => false,
        }
    }

    /// Whether the link carries this command at all.
    pub(crate) fn carried(self) -> bool {
        self != InstallerCommand::HeartbeatAck
    }

    /// Whether [`InstallerCommand::encode`] can encode it.
    pub(crate) fn is_valid(self) -> bool {
        self.write_body(&mut heapless::String::new()).is_ok()
    }

    /// Whether the controller applies another current with it, at once (D2).
    pub(crate) fn changes_current(self) -> bool {
        matches!(
            self,
            InstallerCommand::SetCurrentPersistent(_) | InstallerCommand::SetServiceLevel(_)
        )
    }

    /// Whether the value is read outside the resync, so that one more reading decides (D6).
    pub(crate) fn judged_after_the_resync(self) -> bool {
        matches!(
            self,
            InstallerCommand::SetCalibration { .. } | InstallerCommand::ResetFaultCounters
        )
    }

    /// The table of `m3-controller-installer-tools` D9. Whether `state`, with the boot lock shown or
    /// not, can be the fault of the setting that this command turns off: the command is then the way
    /// out of it, and is accepted although the state does not tell if a vehicle is there. A check
    /// that fails at start shows its own fault, then what Nova writes over it: 0xFE by `$FS` and
    /// 0x00 by `$FE`.
    pub(crate) fn ends_own_fault(self, state: u8, boot_locked: bool) -> bool {
        let (own_fault, in_start_states) = match self {
            // 0x0F: input shorted. Not 0x10 (no rating), which unplugging ends.
            InstallerCommand::SetCableDetection(false) => (0x0F, true),
            InstallerCommand::SetSafetyCheck(check, false) => match check {
                SafetyCheck::GfiSelfTest => (0x09, true),
                SafetyCheck::Ground => (0x07, true),
                SafetyCheck::Temperature => (0x0A, true),
                // A relay that may be closed is not hidden while the controller shows something
                // else.
                SafetyCheck::StuckRelay => (0x08, false),
                // It ends the wait at once: only where the controller sleeps on (D8).
                SafetyCheck::BootLock => return state == 0xFE && boot_locked,
                // Unplugging ends these.
                SafetyCheck::Diode | SafetyCheck::Vent | SafetyCheck::OverCurrent => return false,
            },
            _ => return false,
        };
        let start_state = state == 0x00 || (state == 0xFE && boot_locked);
        state == own_fault || (in_start_states && start_state)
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
                if a < MIN_CURRENT_A =>
            {
                return Err(EncodeError::InvalidArgument)
            }
            InstallerCommand::SetCurrentPersistent(a) => write!(out, "SC {a}"),
            InstallerCommand::SetHardwareMax(a) => write!(out, "SC {a} M"),
            InstallerCommand::HeartbeatAck => out.write_str("SY 165"),
            InstallerCommand::SetCableDetection(on) => write!(out, "FF P {}", u8::from(on)),
            InstallerCommand::SetSafetyCheck(check, on) => {
                write!(out, "FF {} {}", check.feature().letter(), u8::from(on))
            }
            InstallerCommand::SetServiceLevel(ServiceLevel::L1) => out.write_str("SL 1"),
            InstallerCommand::SetServiceLevel(ServiceLevel::L2) => out.write_str("SL 2"),
            InstallerCommand::SetCalibration { scale, offset_ma } => {
                let stored = |v: i32| i16::try_from(v).map_err(|_| EncodeError::InvalidArgument);
                write!(out, "SA {} {}", stored(scale)?, stored(offset_ma)?)
            }
            InstallerCommand::SetDisplayType(DisplayType::Monochrome) => out.write_str("S0 0"),
            InstallerCommand::SetDisplayType(DisplayType::Colour) => out.write_str("S0 1"),
            InstallerCommand::ResetFaultCounters => out.write_str("FC"),
            InstallerCommand::RestartController => out.write_str("FR"),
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

    /// Bodies from the RAPI documentation, checksums computed apart. `$SC 32` and `$FR` are in
    /// `tests/golden`.
    #[test]
    fn every_command_matches_its_golden_frame() {
        use InstallerCommand::*;
        use SafetyCheck::*;
        let calibration = |scale, offset_ma| SetCalibration { scale, offset_ma };
        for (command, id, frame) in [
            (SetCurrentPersistent(32), 0x27, "$SC 32 :27^0A"),
            (SetCurrentPersistent(24), 0x11, "$SC 24 :11^08"),
            (SetHardwareMax(40), 0x12, "$SC 40 M :12^64"),
            (SetServiceLevel(ServiceLevel::L1), 0x13, "$SL 1 :13^32"),
            (SetServiceLevel(ServiceLevel::L2), 0x14, "$SL 2 :14^36"),
            (calibration(220, 0), 0x15, "$SA 220 0 :15^28"),
            (calibration(-32768, 32767), 0x16, "$SA -32768 32767 :16^09"),
            (
                SetDisplayType(DisplayType::Monochrome),
                0x17,
                "$S0 0 :17^4B",
            ),
            (SetDisplayType(DisplayType::Colour), 0x18, "$S0 1 :18^45"),
            (ResetFaultCounters, 0x19, "$FC :19^33"),
            (RestartController, 0xFB, "$FR :FB^2E"),
            (SetSafetyCheck(Diode, false), 0x20, "$FF D 0 :20^48"),
            (SetSafetyCheck(Diode, true), 0x21, "$FF D 1 :21^48"),
            (SetSafetyCheck(Vent, false), 0x20, "$FF V 0 :20^5A"),
            (SetSafetyCheck(Vent, true), 0x21, "$FF V 1 :21^5A"),
            (SetSafetyCheck(Ground, false), 0x20, "$FF G 0 :20^4B"),
            (SetSafetyCheck(Ground, true), 0x21, "$FF G 1 :21^4B"),
            (SetSafetyCheck(StuckRelay, false), 0x20, "$FF R 0 :20^5E"),
            (SetSafetyCheck(StuckRelay, true), 0x21, "$FF R 1 :21^5E"),
            (SetSafetyCheck(GfiSelfTest, false), 0x20, "$FF F 0 :20^4A"),
            (SetSafetyCheck(GfiSelfTest, true), 0x21, "$FF F 1 :21^4A"),
            (SetSafetyCheck(Temperature, false), 0x20, "$FF T 0 :20^58"),
            (SetSafetyCheck(Temperature, true), 0x21, "$FF T 1 :21^58"),
            (SetSafetyCheck(OverCurrent, false), 0x20, "$FF O 0 :20^43"),
            (SetSafetyCheck(OverCurrent, true), 0x21, "$FF O 1 :21^43"),
            (SetSafetyCheck(BootLock, false), 0x20, "$FF L 0 :20^40"),
            (SetSafetyCheck(BootLock, true), 0x21, "$FF L 1 :21^40"),
        ] {
            let f = encode(command, id).unwrap();
            let sent = core::str::from_utf8(f.as_bytes()).unwrap();
            assert_eq!(sent.strip_suffix('\r'), Some(frame));
        }
    }

    /// The controller cuts a number of more than 16 bits without a word.
    #[test]
    fn a_calibration_beyond_16_bits_is_invalid() {
        for (scale, offset_ma) in [
            (32_768, 0),
            (-32_769, 0),
            (0, 32_768),
            (0, -32_769),
            (i32::MAX, i32::MIN),
        ] {
            let command = InstallerCommand::SetCalibration { scale, offset_ma };
            assert!(!command.is_valid());
            assert_eq!(encode(command, 1), Err(EncodeError::InvalidArgument));
        }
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
