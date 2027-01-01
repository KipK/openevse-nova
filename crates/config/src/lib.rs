//! Nova persisted configuration (change `m1-config`): the stored records, validation, secrets and
//! the SNTP wall clock. Sans-IO: no storage, no sockets.
//!
//! [`ConfigManager`] loads the records with the design D4 fail-safes and schedules every
//! write and erase (design D1, D6, D8).
// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(forbid(unsafe_code))))]
#![no_std]

extern crate alloc;

pub mod clock;
mod codec;
mod crc;
mod error;
mod formats;
mod history;
mod manager;
mod nvs;
mod pages;
mod record;
mod rfid;
mod schema;
mod secret;
mod validate;
pub mod wifi;

pub use codec::{max_record_len, RecordBytes, MAX_RECORD_LEN};
pub use crc::{crc32, crc32_update};
pub use error::{Bounds, DecodeError, FieldError};
pub use formats::{storage_not_converted, RecordFormat, ROLLBACK_KINDS, ROLLBACK_SAFE};
pub use history::{
    HistoryOp, HistoryResult, HistoryStorage, HISTORY_MIN_WH, HISTORY_ROWS, HISTORY_SECTORS,
};
pub use manager::{
    certificate_checksum, CertificateOp, Completion, ConfigManager, EnergyStageError, EnergyTicket,
    InstallerTicket, Op, OpResult, PinStatus, RecordStatus, ScheduleError, StageError,
    StagedCertificate, Step, Warnings, CERTIFICATE_MAX, DEFAULT_AP_PSK,
    ENERGY_CLOSE_SAVE_MIN_SPACING_MS, ENERGY_SAVE_PERIOD_MS, LIMIT_WRITE_DELAY_MS,
    LOST_CREDENTIALS_RESET_ORDER, NORMAL_WRITE_PERIOD_MS, RESET_ORDER, RESET_STALLED_FAILURES,
    RETRY_MS,
};
pub use nvs::{classify_nvs, NvsContent, NVS_SECTOR_SIZE};
pub use pages::Pages;
pub use record::{
    charger_config, current_version, decode, decode_credentials, decode_energy, decode_input_token,
    decode_installer, decode_mqtt, decode_provisioning, decode_rfid, decode_system, decode_user,
    decode_user_record, decode_vehicle, encode, Credentials, EnergyBoot, EnergyRecord,
    InputVerifier, Installer, MqttMeasurements, MqttProtocol, MqttSettings, MqttTopic,
    OverrunSignal, PinRecord, Provisioning, Record, RecordKey, SystemConfig, SystemView,
    UserRecord, VehicleSettings, DEFAULT_NOMINAL_VOLTAGE_MV, MQTT_TOPIC_MAX_LEN,
    OVERRUN_DELAY_DEFAULT_S, OVERRUN_DELAY_MAX_S, OVERRUN_DELAY_MIN_S,
};
pub use rfid::{RfidError, RfidSettings, RfidShare, BADGES, BADGE_NAME_MAX, BADGE_NUMBER_MAX};
pub use secret::Secret;
pub use validate::{
    is_valid_host_name, validate_ap_psk, validate_badge_name, validate_badge_number,
    validate_installer, validate_led, validate_mqtt, validate_mqtt_measurements,
    validate_nominal_voltage, validate_pin_record, validate_schedule, validate_session_limit,
    validate_shedding, validate_solar, validate_system, validate_user, validate_vehicle,
    validate_wifi_join, MqttInput, MqttMeasurementsInput, SheddingInput, SolarInput, SolarUpdate,
    SystemInput, VehicleInput, BUILD_FLOOR_UNIX_S, EXTRA_HOST_NAMES_MAX, HOST_NAME_MAX_LEN,
    INSTALLER_MAX_MA_RANGE, INSTALLER_PHASES, USER_LIMIT_MA_RANGE, VOLTAGE_MV_RANGE,
};
