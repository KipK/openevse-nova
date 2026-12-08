//! Nova persisted configuration (change `m1-config`): the record envelope, the v1 schema,
//! validation, secrets and the SNTP wall clock. Sans-IO: no storage, no sockets.
//!
//! The configuration manager (load, staging, write scheduling) is added by group 3 of the
//! change on top of the types and codec here.
#![no_std]
#![forbid(unsafe_code)]

pub mod clock;
mod crc;
mod dto;
mod error;
mod record;
mod secret;
mod validate;

pub use error::{Bounds, DecodeError, FieldError};
pub use record::{
    charger_config, decode, decode_credentials, decode_installer, decode_system, decode_user,
    encode, Credentials, Installer, PinRecord, Record, RecordBytes, RecordKey, SystemConfig,
    SystemView, DEFAULT_NOMINAL_VOLTAGE_MV, MAX_RECORD_LEN, SCHEMA_VERSION,
};
pub use secret::Secret;
pub use validate::{
    validate_installer_max, validate_nominal_voltage, validate_pin_record, validate_system,
    validate_user, SystemInput, BUILD_FLOOR_UNIX_S, INSTALLER_MAX_MA_RANGE, USER_LIMIT_MA_RANGE,
    VOLTAGE_MV_RANGE,
};
