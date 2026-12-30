//! Typed parsing of reply payloads (`Reply::data`). Hex vs decimal follows the controller's
//! `sprintf` formats in `rapi_proc.cpp`. Units are integers (mA, mV, Ws, Wh, s, 0.1 degC).
use crate::decode::{field, DecodeError, Reply, ReplyKind};
use core::str::FromStr;

/// `$GP` reports this raw value for a missing sensor.
const ABSENT_TEMP_DECI_C: i32 = -2560;

fn tokens(data: &str) -> impl Iterator<Item = &str> {
    data.split_ascii_whitespace()
}

// Extra trailing fields are ignored on purpose: parsers read the fields they know and
// stop. A newer controller firmware (or OpenEVSE_Emulator, whose `$GG` adds state and
// error flags) may append fields; that must not make a valid reply undecodable.
// Missing or malformed known fields still fail.

/// Signed decimal field (`%d` / `%ld`): an optional `-`, then digits. `+5`, which
/// `i32::from_str` accepts, is not a controller format.
fn signed(token: Option<&str>) -> Result<i32, DecodeError> {
    let token = token.ok_or(DecodeError::MissingField)?;
    if token.starts_with('+') {
        return Err(DecodeError::BadField);
    }
    token.parse().map_err(|_| DecodeError::BadField)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suffix {
    None,
    T2,
    Core,
    Legacy,
    Samd,
    NoWifi,
    /// `.EU`: `[env:openevse_eu]` (open_evse 8.2.3 `platformio.ini` l.71-76): the base build
    /// plus NO_AUTOSVCLEVEL and EU ratings, without PP_AUTO_AMPACITY. Same RAPI and `$GE`
    /// flags as the plain build of its generation.
    Eu,
    /// Any other suffix: generation, minor and patch are still trusted (design D10).
    Other,
}

/// Controller build, derived from the `$GV` version string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Known {
        /// Major version: 8 (EmonEVSE `.T2`) or 9.
        generation: u8,
        minor: u8,
        patch: u8,
        suffix: Suffix,
        /// False for generations other than 8 and 9: decoded, flags read with the nearest
        /// known table (D10), never validated.
        tested: bool,
    },
    Unknown,
}

impl Variant {
    /// True only for generations 8 and 9; drives the `UntestedController` warning.
    pub fn tested(&self) -> bool {
        matches!(self, Variant::Known { tested: true, .. })
    }

    /// Parse `[D]M.m.p[suffix]`. Whatever follows the three numbers and is no known suffix is
    /// `Suffix::Other`. One leading `D` marks a development build, from generation 9 on: those of
    /// 8.x already have the boot lock flag, which the v8 table does not read. Anything else is
    /// `Unknown`.
    pub fn parse(version: &str) -> Variant {
        let (development, version) = match version.strip_prefix('D') {
            Some(rest) => (true, rest),
            None => (false, version),
        };
        let mut parts = version.splitn(3, '.');
        let (generation, minor) = (parts.next(), parts.next());
        let last = parts.next().unwrap_or_default();
        let digits = last.bytes().take_while(u8::is_ascii_digit).count();
        let (patch, suffix) = last.split_at(digits);
        let number = |part| field::<u8>(part, 10).ok();
        let (Some(generation), Some(minor), Some(patch)) =
            (number(generation), number(minor), number(Some(patch)))
        else {
            return Variant::Unknown;
        };
        if development && generation < 9 {
            return Variant::Unknown;
        }
        let suffix = match suffix.strip_prefix('.') {
            None if suffix.is_empty() => Suffix::None,
            None => Suffix::Other,
            Some(s) if s.eq_ignore_ascii_case("T2") => Suffix::T2,
            Some(s) if s.eq_ignore_ascii_case("core") => Suffix::Core,
            Some(s) if s.eq_ignore_ascii_case("legacy") => Suffix::Legacy,
            Some(s) if s.eq_ignore_ascii_case("SAMD") => Suffix::Samd,
            Some(s) if s.eq_ignore_ascii_case("noWIFI") => Suffix::NoWifi,
            Some(s) if s.eq_ignore_ascii_case("EU") => Suffix::Eu,
            Some(_) => Suffix::Other,
        };
        Variant::Known {
            generation,
            minor,
            patch,
            suffix,
            tested: matches!(generation, 8 | 9),
        }
    }
}

/// `$GV` reply: `<firmware version> <rapi version>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub firmware: heapless::String<24>,
    pub rapi: heapless::String<16>,
    pub variant: Variant,
}

pub fn version(data: &str) -> Result<Version, DecodeError> {
    let mut it = tokens(data);
    let firmware = it.next().ok_or(DecodeError::MissingField)?;
    let rapi = it.next().ok_or(DecodeError::MissingField)?;
    Ok(Version {
        firmware: heapless::String::from_str(firmware).map_err(|_| DecodeError::BadField)?,
        rapi: heapless::String::from_str(rapi).map_err(|_| DecodeError::BadField)?,
        variant: Variant::parse(firmware),
    })
}

/// `$GS`: `%02x %ld %02x %04x`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub state: u8,
    pub elapsed_s: u32,
    pub pilot: u8,
    pub vflags: u16,
}

pub fn status(data: &str) -> Result<Status, DecodeError> {
    let mut it = tokens(data);
    let s = Status {
        state: field(it.next(), 16)?,
        elapsed_s: field(it.next(), 10)?,
        pilot: field(it.next(), 16)?,
        vflags: field(it.next(), 16)?,
    };
    Ok(s)
}

/// `$GG`: `%ld %ld`, charging current in mA and voltage in mV. Negative means unavailable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meter {
    pub current_ma: i32,
    pub voltage_mv: i32,
}

pub fn meter(data: &str) -> Result<Meter, DecodeError> {
    let mut it = tokens(data);
    let m = Meter {
        current_ma: signed(it.next())?,
        voltage_mv: signed(it.next())?,
    };
    Ok(m)
}

/// `$GU`: `%lu %lu`, session energy in Ws and lifetime total in Wh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Energy {
    pub session_ws: u32,
    pub total_wh: u32,
}

pub fn energy(data: &str) -> Result<Energy, DecodeError> {
    let mut it = tokens(data);
    let e = Energy {
        session_ws: field(it.next(), 10)?,
        total_wh: field(it.next(), 10)?,
    };
    Ok(e)
}

/// `$GC`: `%d %d %d %d`, all amps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CurrentRange {
    pub min_a: u8,
    pub hw_max_a: u8,
    pub current_a: u8,
    pub max_a: u8,
}

pub fn current_range(data: &str) -> Result<CurrentRange, DecodeError> {
    let mut it = tokens(data);
    let c = CurrentRange {
        min_a: field(it.next(), 10)?,
        hw_max_a: field(it.next(), 10)?,
        current_a: field(it.next(), 10)?,
        max_a: field(it.next(), 10)?,
    };
    Ok(c)
}

/// `$GE`: `%d %04x`, current in A (decimal) and settings flags (hex).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub current_a: u8,
    pub flags: u16,
}

pub fn settings(data: &str) -> Result<Settings, DecodeError> {
    let mut it = tokens(data);
    let s = Settings {
        current_a: field(it.next(), 10)?,
        flags: field(it.next(), 16)?,
    };
    Ok(s)
}

/// `$GF`: `%x %x %x`, all hex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultCounters {
    pub gfi_trips: u32,
    pub no_ground_trips: u32,
    pub stuck_relay_trips: u32,
}

pub fn fault_counters(data: &str) -> Result<FaultCounters, DecodeError> {
    let mut it = tokens(data);
    let f = FaultCounters {
        gfi_trips: field(it.next(), 16)?,
        no_ground_trips: field(it.next(), 16)?,
        stuck_relay_trips: field(it.next(), 16)?,
    };
    Ok(f)
}

/// `$GA`: `%d %d`, the current sensor as the controller stores it, two signed 16-bit numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Calibration {
    pub scale: i16,
    pub offset_ma: i16,
}

pub fn calibration(data: &str) -> Result<Calibration, DecodeError> {
    let mut it = tokens(data);
    let mut stored = || i16::try_from(signed(it.next())?).map_err(|_| DecodeError::BadField);
    Ok(Calibration {
        scale: stored()?,
        offset_ma: stored()?,
    })
}

/// `$GP`: three sensors (DS3231, MCP9808, TMP007) in 0.1 degC; `None` when absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Temperatures {
    pub ds3231_deci_c: Option<i16>,
    pub mcp9808_deci_c: Option<i16>,
    pub tmp007_deci_c: Option<i16>,
}

fn temperature(token: Option<&str>) -> Result<Option<i16>, DecodeError> {
    let raw = signed(token)?;
    if raw == ABSENT_TEMP_DECI_C {
        return Ok(None);
    }
    i16::try_from(raw)
        .map(Some)
        .map_err(|_| DecodeError::BadField)
}

pub fn temperatures(data: &str) -> Result<Temperatures, DecodeError> {
    let mut it = tokens(data);
    let t = Temperatures {
        ds3231_deci_c: temperature(it.next())?,
        mcp9808_deci_c: temperature(it.next())?,
        tmp007_deci_c: temperature(it.next())?,
    };
    Ok(t)
}

/// Result of `$SC n V`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurrentResult {
    /// `$OK n`: applied as requested.
    Applied(u8),
    /// `$NK n`: the reply carries the current now in force `n`. Either the request was
    /// clamped to `n` and applied, or a raise was refused during over-temperature and `n`
    /// is the unchanged current. Compare with the request to tell them apart.
    Clamped(u8),
    /// `$NK` without a value: refused.
    Rejected,
}

pub fn current_result(reply: &Reply) -> Result<CurrentResult, DecodeError> {
    let mut it = tokens(&reply.data);
    let applied = it.next();
    match (reply.kind, applied) {
        (ReplyKind::Nk, None) => Ok(CurrentResult::Rejected),
        (kind, token) => {
            let a = field(token, 10)?;
            Ok(match kind {
                ReplyKind::Ok => CurrentResult::Applied(a),
                ReplyKind::Nk => CurrentResult::Clamped(a),
            })
        }
    }
}

/// `$SY`/`$GY`: `%d %d %d` interval (s), fallback current (A), trigger state.
/// After a `$SY` pulse a `$NK` reply means a pulse was missed (see `Command::HeartbeatPulse`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heartbeat {
    pub interval_s: u16,
    pub fallback_a: u8,
    pub trigger: u16,
}

pub fn heartbeat(data: &str) -> Result<Heartbeat, DecodeError> {
    let mut it = tokens(data);
    let h = Heartbeat {
        interval_s: field(it.next(), 10)?,
        fallback_a: field(it.next(), 10)?,
        trigger: field(it.next(), 10)?,
    };
    Ok(h)
}

/// Result of `$SB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootLock {
    /// `$OK 0`: boot lock released.
    Released,
    /// `$OK 1`: refused (controller in fault); stays locked.
    Refused,
}

pub fn boot_lock(data: &str) -> Result<BootLock, DecodeError> {
    let mut it = tokens(data);
    let r = match field::<u8>(it.next(), 10)? {
        0 => BootLock::Released,
        1 => BootLock::Refused,
        _ => return Err(DecodeError::BadField),
    };
    Ok(r)
}
