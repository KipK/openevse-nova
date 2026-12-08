//! Record envelope and conversions between the persisted DTOs and the domain types.
//!
//! Envelope (design D2): `key u8 | version u8 | postcard payload | CRC-32 LE`, the CRC
//! covering everything before it.
use core::fmt;

use evse_core::charger::{ChargerConfig, Mode, TemporarySetting, UserSettings};
use heapless::{String, Vec};

use crate::crc::crc32;
use crate::dto::{CredentialsV1, InstallerV1, ModeV1, SystemV1, TemporaryV1, UserV1};
use crate::error::{DecodeError, FieldError};
use crate::secret::Secret;
use crate::validate::{
    validate_installer_max, validate_pin_record, validate_system, validate_user, SystemInput,
};

/// Largest record (envelope included); also the buffer size the backend must provide.
pub const MAX_RECORD_LEN: usize = 256;
/// Highest schema version this firmware writes and reads.
pub const SCHEMA_VERSION: u8 = 1;
/// Nominal voltage when the system record is absent or unreadable (design D4).
pub const DEFAULT_NOMINAL_VOLTAGE_MV: u32 = 230_000;

const HEADER_LEN: usize = 2;
const CRC_LEN: usize = 4;

pub type RecordBytes = Vec<u8, MAX_RECORD_LEN>;

/// Storage key of each record (design D2). The numbers are part of the flash format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RecordKey {
    User = 1,
    Installer = 2,
    System = 3,
    Credentials = 4,
}

impl RecordKey {
    pub const ALL: [RecordKey; 4] = [
        RecordKey::User,
        RecordKey::Installer,
        RecordKey::System,
        RecordKey::Credentials,
    ];

    pub fn from_u8(v: u8) -> Option<RecordKey> {
        Self::ALL.into_iter().find(|k| *k as u8 == v)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Installer {
    pub max_current_ma: u32,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SystemConfig {
    pub nominal_voltage_mv: u32,
    pub hostname: String<32>,
    pub wifi_ssid: String<32>,
    pub wifi_psk: Secret<63>,
    /// Empty = SNTP disabled.
    pub sntp_server: String<64>,
}

impl SystemConfig {
    /// Fail-safe when the record is absent or unreadable (design D4): no STA, hostname
    /// `nova-<id>`, SNTP `pool.ntp.org`, 230000 mV. `device_id` is the last 3 MAC bytes.
    pub fn fail_safe(device_id: [u8; 3]) -> SystemConfig {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut hostname = String::new();
        let _ = hostname.push_str("nova-");
        for b in device_id {
            let _ = hostname.push(HEX[usize::from(b >> 4)] as char);
            let _ = hostname.push(HEX[usize::from(b & 15)] as char);
        }
        let mut sntp_server = String::new();
        let _ = sntp_server.push_str("pool.ntp.org");
        SystemConfig {
            nominal_voltage_mv: DEFAULT_NOMINAL_VOLTAGE_MV,
            hostname,
            wifi_ssid: String::new(),
            wifi_psk: Secret::empty(),
            sntp_server,
        }
    }
}

impl fmt::Debug for SystemConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SystemConfig")
            .field("nominal_voltage_mv", &self.nominal_voltage_mv)
            .field("hostname", &self.hostname)
            .field("wifi_ssid", &self.wifi_ssid)
            .field("wifi_psk", &self.wifi_psk)
            .field("sntp_server", &self.sntp_server)
            .finish()
    }
}

/// What clients may see of the system record: secrets as `*_set` flags (design D7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemView {
    pub nominal_voltage_mv: u32,
    pub hostname: String<32>,
    pub wifi_ssid: String<32>,
    pub wifi_psk_set: bool,
    pub sntp_server: String<64>,
}

impl From<&SystemConfig> for SystemView {
    fn from(s: &SystemConfig) -> SystemView {
        SystemView {
            nominal_voltage_mv: s.nominal_voltage_mv,
            hostname: s.hostname.clone(),
            wifi_ssid: s.wifi_ssid.clone(),
            wifi_psk_set: s.wifi_psk.is_set(),
            sntp_server: s.sntp_server.clone(),
        }
    }
}

/// Salted installer PIN hash, produced and checked by `m1-api-v1`.
#[derive(Clone, PartialEq, Eq)]
pub struct PinRecord {
    pub alg: u8,
    pub iterations: u32,
    pub salt: [u8; 16],
    pub hash: [u8; 32],
}

impl fmt::Debug for PinRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinRecord")
            .field("alg", &self.alg)
            .field("iterations", &self.iterations)
            .field("salt", &"<redacted>")
            .field("hash", &"<redacted>")
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credentials {
    pub installer_pin: PinRecord,
}

/// A decoded, valid record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    User(UserSettings),
    Installer(Installer),
    System(SystemConfig),
    Credentials(Credentials),
}

impl Record {
    pub fn key(&self) -> RecordKey {
        match self {
            Record::User(_) => RecordKey::User,
            Record::Installer(_) => RecordKey::Installer,
            Record::System(_) => RecordKey::System,
            Record::Credentials(_) => RecordKey::Credentials,
        }
    }
}

/// `ChargerConfig` from the stored records: the heartbeat and every other link setting
/// stay at their defaults (design D3, review item 5); only the voltage comes from `system`.
pub fn charger_config(installer: &Installer, system: &SystemConfig) -> ChargerConfig {
    let mut cfg = ChargerConfig::new(installer.max_current_ma);
    cfg.link.voltage_mv = system.nominal_voltage_mv;
    cfg
}

/// Validate, then serialise as the current schema version.
pub fn encode(record: &Record) -> Result<RecordBytes, FieldError> {
    let mut payload = [0u8; MAX_RECORD_LEN - HEADER_LEN - CRC_LEN];
    let used = match record {
        Record::User(u) => {
            validate_user(u)?;
            to_payload(&user_to_dto(u), &mut payload)?
        }
        Record::Installer(i) => {
            validate_installer_max(i.max_current_ma)?;
            to_payload(
                &InstallerV1 {
                    max_current_ma: i.max_current_ma,
                },
                &mut payload,
            )?
        }
        Record::System(s) => {
            let dto = system_to_dto(s)?;
            to_payload(&dto, &mut payload)?
        }
        Record::Credentials(c) => {
            validate_pin_record(&c.installer_pin)?;
            to_payload(
                &CredentialsV1 {
                    alg: c.installer_pin.alg,
                    iterations: c.installer_pin.iterations,
                    salt: c.installer_pin.salt,
                    hash: c.installer_pin.hash,
                },
                &mut payload,
            )?
        }
    };
    let mut out = RecordBytes::new();
    let too_big = || FieldError::format("record", "does not fit in 256 bytes");
    out.push(record.key() as u8).map_err(|_| too_big())?;
    out.push(SCHEMA_VERSION).map_err(|_| too_big())?;
    out.extend_from_slice(&payload[..used])
        .map_err(|_| too_big())?;
    let crc = crc32(&out);
    out.extend_from_slice(&crc.to_le_bytes())
        .map_err(|_| too_big())?;
    Ok(out)
}

fn to_payload<T: serde::Serialize>(v: &T, buf: &mut [u8]) -> Result<usize, FieldError> {
    postcard::to_slice(v, buf)
        .map(|s| s.len())
        .map_err(|_| FieldError::format("record", "does not fit in 256 bytes"))
}

/// Total over arbitrary bytes: never panics. `key` is the key the bytes were stored under.
pub fn decode(key: RecordKey, bytes: &[u8]) -> Result<Record, DecodeError> {
    if bytes.len() < HEADER_LEN + CRC_LEN {
        return Err(DecodeError::TooShort);
    }
    if bytes.len() > MAX_RECORD_LEN {
        return Err(DecodeError::TooLong);
    }
    let (body, crc_bytes) = bytes.split_at(bytes.len() - CRC_LEN);
    let stored = u32::from_le_bytes([crc_bytes[0], crc_bytes[1], crc_bytes[2], crc_bytes[3]]);
    if crc32(body) != stored {
        return Err(DecodeError::BadCrc);
    }
    if body[0] != key as u8 {
        return Err(DecodeError::WrongKey);
    }
    let payload = &body[HEADER_LEN..];
    match body[1] {
        SCHEMA_VERSION => decode_v1(key, payload),
        0 => Err(DecodeError::UnknownVersion(0)),
        v => Err(DecodeError::NewerVersion(v)),
    }
}

fn parse<'a, T: serde::Deserialize<'a>>(payload: &'a [u8]) -> Result<T, DecodeError> {
    let (v, rest) = postcard::take_from_bytes(payload).map_err(|_| DecodeError::Payload)?;
    if rest.is_empty() {
        Ok(v)
    } else {
        Err(DecodeError::Payload)
    }
}

fn decode_v1(key: RecordKey, payload: &[u8]) -> Result<Record, DecodeError> {
    let invalid = DecodeError::Invalid;
    match key {
        RecordKey::User => {
            let u = user_from_dto(parse::<UserV1>(payload)?);
            validate_user(&u).map_err(invalid)?;
            Ok(Record::User(u))
        }
        RecordKey::Installer => {
            let d = parse::<InstallerV1>(payload)?;
            validate_installer_max(d.max_current_ma)
                .map(Record::Installer)
                .map_err(invalid)
        }
        RecordKey::System => {
            let d = parse::<SystemV1>(payload)?;
            validate_system(&SystemInput {
                nominal_voltage_mv: d.nominal_voltage_mv,
                hostname: &d.hostname,
                wifi_ssid: &d.wifi_ssid,
                wifi_psk: &d.wifi_psk,
                sntp_server: &d.sntp_server,
            })
            .map(Record::System)
            .map_err(invalid)
        }
        RecordKey::Credentials => {
            let d = parse::<CredentialsV1>(payload)?;
            let pin = PinRecord {
                alg: d.alg,
                iterations: d.iterations,
                salt: d.salt,
                hash: d.hash,
            };
            validate_pin_record(&pin).map_err(invalid)?;
            Ok(Record::Credentials(Credentials { installer_pin: pin }))
        }
    }
}

fn user_to_dto(u: &UserSettings) -> UserV1 {
    UserV1 {
        mode: match u.mode {
            Mode::Normal => ModeV1::Normal,
            Mode::Off => ModeV1::Off,
        },
        permanent_ma: u.permanent_ma,
        temporary: u.temporary.map(|t| TemporaryV1 {
            limit_ma: t.limit_ma,
            set_at_unix_s: t.set_at_unix_s,
            until_unix_s: t.until_unix_s,
        }),
    }
}

fn user_from_dto(d: UserV1) -> UserSettings {
    UserSettings {
        mode: match d.mode {
            ModeV1::Normal => Mode::Normal,
            ModeV1::Off => Mode::Off,
        },
        permanent_ma: d.permanent_ma,
        temporary: d.temporary.map(|t| TemporarySetting {
            limit_ma: t.limit_ma,
            set_at_unix_s: t.set_at_unix_s,
            until_unix_s: t.until_unix_s,
        }),
    }
}

fn system_to_dto(s: &SystemConfig) -> Result<SystemV1, FieldError> {
    let psk = core::str::from_utf8(s.wifi_psk.expose())
        .map_err(|_| FieldError::format("wifi_psk", "printable ASCII"))?;
    // Re-validate: the fields are public, so the value may not come from `validate_system`.
    validate_system(&SystemInput {
        nominal_voltage_mv: s.nominal_voltage_mv,
        hostname: &s.hostname,
        wifi_ssid: &s.wifi_ssid,
        wifi_psk: psk,
        sntp_server: &s.sntp_server,
    })?;
    Ok(SystemV1 {
        nominal_voltage_mv: s.nominal_voltage_mv,
        hostname: s.hostname.clone(),
        wifi_ssid: s.wifi_ssid.clone(),
        wifi_psk: String::try_from(psk).map_err(|_| FieldError::length("wifi_psk", 0, 63))?,
        sntp_server: s.sntp_server.clone(),
    })
}
