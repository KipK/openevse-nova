//! Nova persisted configuration (change `m1-config`): the record envelope, the v1 schema,
//! validation, secrets and the SNTP wall clock. Sans-IO: no storage, no sockets.
//!
//! [`ConfigManager`] loads the records with the design D4 fail-safes and schedules every
//! write and erase (design D1, D6, D8).
// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(forbid(unsafe_code))))]
#![no_std]

pub mod clock;
mod crc;
mod dto;
mod error;
mod formats;
mod manager;
mod nvs;
mod record;
mod secret;
mod validate;
pub mod wifi;

pub use error::{Bounds, DecodeError, FieldError};
pub use formats::{FormatGate, RecordFormat, ROLLBACK_KINDS, ROLLBACK_SAFE};
pub use manager::{
    Completion, ConfigManager, EnergyStageError, EnergyTicket, InstallerTicket, Op, PinStatus,
    RecordStatus, ScheduleError, StageError, Step, Warnings, DEFAULT_AP_PSK,
    ENERGY_CLOSE_SAVE_MIN_SPACING_MS, ENERGY_SAVE_PERIOD_MS, LIMIT_WRITE_DELAY_MS,
    NORMAL_WRITE_PERIOD_MS, RESET_ORDER, RESET_STALLED_FAILURES, RETRY_MS,
};
pub use nvs::{classify_nvs, NvsContent, NVS_SECTOR_SIZE};
pub use record::{
    charger_config, current_version, decode, decode_credentials, decode_energy, decode_installer,
    decode_mqtt, decode_provisioning, decode_system, decode_system_report, decode_user,
    decode_user_record, encode, encode_version, Credentials, DecodedSystem, EnergyBoot,
    EnergyRecord, Installer, MqttMeasurements, MqttProtocol, MqttSettings, MqttTopic, PinRecord,
    Provisioning, Record, RecordBytes, RecordKey, SystemConfig, SystemView, UserRecord,
    DEFAULT_NOMINAL_VOLTAGE_MV, MAX_RECORD_LEN, MQTT_TOPIC_MAX_LEN,
};
pub use secret::Secret;
pub use validate::{
    is_valid_host_name, validate_ap_psk, validate_installer, validate_mqtt,
    validate_mqtt_measurements, validate_nominal_voltage, validate_pin_record, validate_schedule,
    validate_session_limit, validate_shedding, validate_solar, validate_system, validate_user,
    validate_wifi_join, MqttInput, MqttMeasurementsInput, SheddingInput, SolarInput, SolarUpdate,
    SystemInput, BUILD_FLOOR_UNIX_S, EXTRA_HOST_NAMES_MAX, HOST_NAME_MAX_LEN,
    INSTALLER_MAX_MA_RANGE, INSTALLER_PHASES, USER_LIMIT_MA_RANGE, VOLTAGE_MV_RANGE,
};
