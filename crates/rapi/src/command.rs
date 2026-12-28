use crate::frame::EncodeError;
use core::fmt::Write;

/// What `$FF <letter> <0|1>` turns on or off, kept by the controller in its EEPROM.
///
/// [`Command::SetFeature`] encodes the front button (`B`) only. Every other one is refused with
/// [`EncodeError::Forbidden`] in both directions: the safety checks and the boot lock are
/// [`crate::InstallerCommand::SetSafetyCheck`] (change `m3-controller-installer-tools`, D4), and
/// Nova never sets `Z`. Not representable at all: echo (`E`, controller echo bug), and the cable
/// detection (`P`), which is [`crate::InstallerCommand::SetCableDetection`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    ButtonEnable,
    BootLock,
    DiodeCheck,
    GfiSelfTest,
    GroundCheck,
    StuckRelayCheck,
    TempCheck,
    VentRequired,
    OverCurrentCheck,
    ZeroCrossingRelay,
}

impl Feature {
    pub(crate) fn letter(self) -> char {
        match self {
            Feature::ButtonEnable => 'B',
            Feature::BootLock => 'L',
            Feature::DiodeCheck => 'D',
            Feature::GfiSelfTest => 'F',
            Feature::GroundCheck => 'G',
            Feature::StuckRelayCheck => 'R',
            Feature::TempCheck => 'T',
            Feature::VentRequired => 'V',
            Feature::OverCurrentCheck => 'O',
            Feature::ZeroCrossingRelay => 'Z',
        }
    }
}

/// Commands Nova may send. There is deliberately no raw-string variant: the forbidden
/// commands (`$SC n M`, `$FF <safety>`, `$Z0`, `$FF E`, `$SK` without argument, `$FC`)
/// have no representation here, except `SetFeature` which is checked at encode time.
/// Commands that must not run unauthenticated (what the controller keeps in its EEPROM, `$SY 165`,
/// `$FR`) are [`crate::InstallerCommand`]s, encodable only with an [`crate::InstallerGrant`]
/// (change `m1-api-v1`, design D13).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    GetVersion,
    GetState,
    /// `$GC`: min, max hardware, current and max configured amps.
    GetCurrentRange,
    GetSettings,
    GetFaultCounters,
    /// `$GA`: scale and offset of the current sensor.
    GetCalibration,
    /// `$GG`: charging current (mA) and voltage (mV).
    GetMeter,
    GetEnergy,
    GetTemperatures,
    GetHeartbeat,
    /// `$SC n V`: volatile current, 6..=255 A (controller clamps to its own maximum).
    SetCurrentVolatile(u8),
    /// `$FS`: graceful pause.
    Sleep,
    /// `$FE`: resume.
    Enable,
    /// `$FD`: hard disable. Exceptional use only.
    Disable,
    /// `$SB`: release the post-reboot boot lock.
    ClearBootLock,
    /// `$SV mv`.
    SetVoltage(u32),
    /// `$SY interval 6`: interval 1..=60 s (AVR overflow bug above 60; 0 would disable
    /// supervision). The fallback is always 6 A (project decision, spec section 21.5), and
    /// is deliberately not a parameter: the controller only lowers the current on a missed
    /// pulse when the fallback is below the present current, so a higher fallback would
    /// silently disable comms-loss protection.
    Heartbeat {
        interval_s: u8,
    },
    /// `$SY`: bare heartbeat pulse (send every interval/3). A `$NK` reply means a pulse
    /// was missed: clear it with [`Command::Heartbeat`] (`$SY <i> 6`), which leaves the
    /// current at the fallback, then re-send `SetCurrentVolatile` (change
    /// `m1-rapi-link-and-constraints`, design D7; [`crate::link`] does this).
    HeartbeatPulse,
    /// `$F0`: who writes the display from now on, the controller (`$F0 1`) or Nova (`$F0 0`).
    LcdByController(bool),
    /// `$FP x y text`: 1 to 16 printable ASCII characters without `$ ^ *`, 5 spaces at most, in any
    /// place (change `m4-controller-display`, D6).
    LcdPrint {
        x: u8,
        y: u8,
        text: heapless::String<16>,
    },
    /// `$FB c`: the backlight, 0 (off) to 7.
    LcdBacklight(u8),
    SetFeature {
        feature: Feature,
        enabled: bool,
    },
}

impl Command {
    /// Build an LCD print; fails with `InvalidArgument` if the text is longer than the
    /// 16-character LCD line. Characters and spaces are checked when the command is encoded.
    pub fn lcd_print(x: u8, y: u8, text: &str) -> Result<Command, EncodeError> {
        let mut s = heapless::String::new();
        s.push_str(text).map_err(|_| EncodeError::InvalidArgument)?;
        Ok(Command::LcdPrint { x, y, text: s })
    }

    /// Writes `CMD args` (no `$`, no seq id, no checksum).
    pub(crate) fn write_body(&self, out: &mut heapless::String<64>) -> Result<(), EncodeError> {
        let r = match self {
            Command::GetVersion => out.write_str("GV"),
            Command::GetState => out.write_str("GS"),
            Command::GetCurrentRange => out.write_str("GC"),
            Command::GetSettings => out.write_str("GE"),
            Command::GetFaultCounters => out.write_str("GF"),
            Command::GetCalibration => out.write_str("GA"),
            Command::GetMeter => out.write_str("GG"),
            Command::GetEnergy => out.write_str("GU"),
            Command::GetTemperatures => out.write_str("GP"),
            Command::GetHeartbeat => out.write_str("GY"),
            Command::SetCurrentVolatile(a) => {
                if *a < 6 {
                    return Err(EncodeError::InvalidArgument);
                }
                write!(out, "SC {a} V")
            }
            Command::Sleep => out.write_str("FS"),
            Command::Enable => out.write_str("FE"),
            Command::Disable => out.write_str("FD"),
            Command::ClearBootLock => out.write_str("SB"),
            Command::SetVoltage(mv) => write!(out, "SV {mv}"),
            Command::Heartbeat { interval_s } => {
                if !(1..=60).contains(interval_s) {
                    return Err(EncodeError::InvalidArgument);
                }
                write!(out, "SY {interval_s} 6")
            }
            Command::HeartbeatPulse => out.write_str("SY"),
            Command::LcdByController(on) => write!(out, "F0 {}", u8::from(*on)),
            Command::LcdPrint { x, y, text } => {
                let spaces = text.bytes().filter(|b| *b == b' ').count();
                if text.is_empty() || !text.bytes().all(is_lcd_char) || spaces > MAX_LCD_SPACES {
                    return Err(EncodeError::InvalidArgument);
                }
                write!(out, "FP {x} {y} {text}")
            }
            Command::LcdBacklight(colour) => {
                if *colour > MAX_LCD_COLOUR {
                    return Err(EncodeError::InvalidArgument);
                }
                write!(out, "FB {colour}")
            }
            Command::SetFeature { feature, enabled } => {
                if *feature != Feature::ButtonEnable {
                    return Err(EncodeError::Forbidden);
                }
                write!(out, "FF {} {}", feature.letter(), u8::from(*enabled))
            }
        };
        r.map_err(|_| EncodeError::FrameTooLong)
    }
}

/// The controller starts a word at every space, puts them all back for `$FP`, and refuses a frame of
/// more than 10 words (`ESRAPI_MAX_ARGS`) with a bare `$NK`: `FP x y` and the link's ` :SS` leave
/// room for 6, so for 5 spaces.
pub(crate) const MAX_LCD_SPACES: usize = 5;
/// White.
pub(crate) const MAX_LCD_COLOUR: u8 = 7;

/// `*` starts the controller's additive checksum. A colon only matters as the first character of the
/// last word, which is always the link's sequence id.
pub(crate) fn is_lcd_char(b: u8) -> bool {
    (0x20..0x7F).contains(&b) && !matches!(b, b'$' | b'^' | b'*')
}

/// The stricter rule of the debug console, whose text is typed: no colon, single spaces, none at
/// either end.
pub(crate) fn check_console_lcd_text(text: &str) -> Result<(), EncodeError> {
    let printable = text.bytes().all(|b| is_lcd_char(b) && b != b':');
    let spacing_ok = !text.is_empty()
        && !text.starts_with(' ')
        && !text.ends_with(' ')
        && !text.contains("  ")
        && text.bytes().filter(|b| *b == b' ').count() <= MAX_LCD_SPACES;
    if printable && spacing_ok {
        Ok(())
    } else {
        Err(EncodeError::InvalidArgument)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{encode, SeqId};

    /// Spec "Normal commands": the match is exhaustive, so a new variant must be listed here,
    /// and none of the listed ones encodes a persistent `$SC n`, `$SC n M` or `$SY 165`. `$FF` has
    /// a test of its own below.
    #[test]
    fn scenario_normal_commands() {
        let samples = [
            Command::GetVersion,
            Command::GetState,
            Command::GetCurrentRange,
            Command::GetSettings,
            Command::GetFaultCounters,
            Command::GetCalibration,
            Command::GetMeter,
            Command::GetEnergy,
            Command::GetTemperatures,
            Command::GetHeartbeat,
            Command::SetCurrentVolatile(32),
            Command::Sleep,
            Command::Enable,
            Command::Disable,
            Command::ClearBootLock,
            Command::SetVoltage(230_000),
            Command::Heartbeat { interval_s: 30 },
            Command::HeartbeatPulse,
            Command::LcdByController(false),
            Command::lcd_print(0, 0, "Nova").unwrap(),
            Command::LcdBacklight(7),
            Command::SetFeature {
                feature: Feature::ButtonEnable,
                enabled: false,
            },
        ];
        for cmd in &samples {
            // No wildcard: adding a variant fails to compile until it is reviewed here.
            match cmd {
                Command::GetVersion
                | Command::GetState
                | Command::GetCurrentRange
                | Command::GetSettings
                | Command::GetFaultCounters
                | Command::GetCalibration
                | Command::GetMeter
                | Command::GetEnergy
                | Command::GetTemperatures
                | Command::GetHeartbeat
                | Command::SetCurrentVolatile(_)
                | Command::Sleep
                | Command::Enable
                | Command::Disable
                | Command::ClearBootLock
                | Command::SetVoltage(_)
                | Command::Heartbeat { .. }
                | Command::HeartbeatPulse
                | Command::LcdByController(_)
                | Command::LcdPrint { .. }
                | Command::LcdBacklight(_)
                | Command::SetFeature { .. } => {}
            }
            let frame = encode(cmd, SeqId::FIRST).unwrap();
            let text = core::str::from_utf8(frame.as_bytes()).unwrap();
            let body = text.split(" :").next().unwrap();
            assert!(!body.starts_with("$SC") || body.ends_with(" V"), "{body}");
            assert_ne!(body, "$SY 165");
        }
    }

    /// Change `m3-controller-installer-tools`, D4: neither direction, for any letter but `B`.
    #[test]
    fn a_normal_command_sets_the_front_button_only() {
        for feature in [
            Feature::ButtonEnable,
            Feature::BootLock,
            Feature::DiodeCheck,
            Feature::GfiSelfTest,
            Feature::GroundCheck,
            Feature::StuckRelayCheck,
            Feature::TempCheck,
            Feature::VentRequired,
            Feature::OverCurrentCheck,
            Feature::ZeroCrossingRelay,
        ] {
            for enabled in [false, true] {
                let frame = encode(&Command::SetFeature { feature, enabled }, SeqId::FIRST);
                if feature == Feature::ButtonEnable {
                    assert!(frame.unwrap().as_bytes().starts_with(b"$FF B "));
                } else {
                    assert_eq!(frame, Err(EncodeError::Forbidden), "{feature:?} {enabled}");
                }
            }
        }
    }
}
