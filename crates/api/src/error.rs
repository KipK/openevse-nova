//! Errors the guard, the router and the installer authorization produce (design D4). Errors
//! that come from the charger are added by task 3.1. No variant carries a secret.

use evse_core::charger::Rejected;
use evse_core::constraints::Gates;
use evse_core::measurement::RangeUnit;

use crate::console::Refusal;
use crate::lockout::Refused;

/// A refused request: an HTTP status and a snake_case code, no human message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiError {
    /// 400: not JSON, unknown or missing field, wrong type, unconfirmed factory reset.
    InvalidBody,
    /// 422: a well-typed value outside its range or format. Bounds are values for integers and
    /// lengths for strings, `None` when the contract names none.
    InvalidField {
        field: &'static str,
        min: Option<u32>,
        max: Option<u32>,
    },
    /// 422: `phases` is not 1 or 3 (m2-phases-energy-meter D9): `invalid_field` with the allowed
    /// values. A variant of its own, not a field and a slice in [`Self::InvalidField`], to keep
    /// this type small (the console's refusal holds one).
    InvalidPhases,
    /// 422: the MQTT connection texts and measurement topics do not fit in storage together
    /// (m2-solar-divert D8): no field is at fault, `over_bytes` must be removed.
    TextsTooLong { over_bytes: u16 },
    /// 401: an `Authorization` header over its bound, or a missing, unknown or expired token.
    Unauthorized,
    /// 401: wrong PIN; it counted toward the lockout.
    WrongPin,
    /// 403: Host or Origin rejected (DNS rebinding, CSRF).
    OriginRejected,
    /// 404: unknown path.
    NotFound,
    /// 405: known path, wrong method.
    MethodNotAllowed,
    /// 413: body over 1024 bytes.
    BodyTooLarge,
    /// 415: write without exactly `application/json`.
    UnsupportedMediaType,
    /// 426: `/api/v1/events` without a WebSocket upgrade.
    UpgradeRequired,
    /// 409: installer route on an unclaimed unit, or login before the first PIN.
    PinNotSet,
    /// 409: first-PIN request on a unit whose claim is already being written.
    PinAlreadySet,
    /// 409: credentials lost on a commissioned unit; only a physical erase recovers.
    RecoveryRequired,
    /// 429 with `Retry-After`: PIN checks locked, or another PIN operation is running.
    LockedOut { retry_after_s: u32 },
    /// 503: nothing applied; retrying is safe.
    Busy,
    /// 503: the storage write failed; nothing changed.
    StorageError,
    /// 422: a current limit outside 6000 mA ..= the installer maximum.
    LimitOutOfRange { min_ma: u32, max_ma: u32 },
    /// 422: a temporary-limit duration outside its range.
    DurationOutOfRange { min_s: u32, max_s: u32 },
    /// 422: a session limit in energy outside its range.
    EnergyOutOfRange { min_wh: u32, max_wh: u32 },
    /// 422: a session limit in state of charge outside its range.
    SocOutOfRange { min_pct: u32, max_pct: u32 },
    /// 422: a session limit in range outside its bounds, which are in the unit of the request.
    RangeOutOfRange { unit: RangeUnit, min: u32, max: u32 },
    /// 409: a session limit on a value of the car that is not available in its unit.
    VehicleValueUnavailable,
    /// 409: a temporary limit needs the wall clock.
    ClockNotSet,
    /// 409: mode Off.
    ModeOff,
    /// 409: mode Solar while the solar option is off.
    SolarOff,
    /// 409: mode Scheduled while the schedule is off.
    ScheduleOff,
    /// 409: solar settings with the option off while the mode is Solar.
    SolarModeActive,
    /// 409: the schedule turned off while the mode is Scheduled.
    ScheduleModeActive,
    /// 409: a Boost in mode Normal, where there is nothing to pass over.
    BoostNotNeeded,
    /// 409: these gates are closed.
    GateClosed(Gates),
    /// 409: the controller was disabled by someone else.
    ControllerDisabled,
    /// 409: a resume inside the minimum off time.
    TooSoon { retry_after_s: u32 },
    /// 504: queued, no reply within 1000 ms; the client must re-read the state.
    OutcomeUnknown,
    /// 504: installer maximum stored, charger not yet confirmed.
    StoredApplyPending,
    /// 503: factory-reset pause not confirmed; nothing erased.
    PauseNotConfirmed,
    /// 503: four long-lived clients already connected.
    TooManyClients,
    /// 503: the Wi-Fi scan failed (radio error, no result within 5 s, or an instant answer).
    ScanFailed,
    /// 411: the firmware upload has no `Content-Length`.
    LengthRequired,
    /// 413: the image is larger than the target slot (`m1-ota` D2).
    ImageTooLarge { max_bytes: u32 },
    /// 401: the firmware upload has no usable `Nova-Installer-Pin`; nothing was counted.
    PinRequired,
    /// 409: no OTA layout known, usable, or no writable record storage.
    OtaUnavailable,
    /// 409: another firmware update runs, or its switch is done and the restart is pending.
    UpdateInProgress,
    /// 409: the running image is not confirmed yet.
    ImageNotConfirmed,
    /// 409: shedding settings while no installer maximum is set, or no phase count was chosen
    /// (`m2-load-shedding` D8).
    LimitsNotSet,
    /// 409: the charger is charging on a fresh reading (`m2-ota-not-while-charging` D1).
    ChargeInProgress,
    /// 409: a foreign image without `confirm=foreign-image`.
    ConfirmationRequired,
    /// 409: a vehicle is connected (foreign image).
    VehicleConnected,
    /// 409: the controller state is not known well enough (foreign image).
    ControllerStateUnknown,
    /// 422: the image failed validation; `reason` is the parser's failing reason.
    InvalidImage { reason: &'static str },
    /// 409: a console command while `rapi_console` is off.
    ConsoleDisabled,
    /// 409: a console command while the RAPI link is not synced.
    LinkNotReady,
    /// 409: an energy import was already done since the last reset (`m2-phases-energy-meter` D7).
    ImportNotAllowed,
    /// 409: the controller's total differs from the one the installer confirmed.
    ControllerTotalChanged,
    /// 409: a session is opening or closing, or no status reading followed the `$GU` answer.
    SessionChanging,
    /// 503: the `$GU` read for an energy import failed: link not up, or no answer within 5000 ms.
    /// Same code as [`Self::LinkNotReady`], which is a 409 of the console.
    EnergyLinkNotReady,
    /// 504: a meter reset or import not stored within 5000 ms; the job still completes and the
    /// state shows the result.
    SavePending,
    /// 422 for a parse class or `above_installer_max`, 409 for a state condition
    /// (`m1-debug-console` D4): a console command that must not be sent.
    CommandRefused(Refusal),
}

impl ApiError {
    pub const fn status(self) -> u16 {
        match self {
            Self::InvalidBody => 400,
            Self::Unauthorized | Self::WrongPin | Self::PinRequired => 401,
            Self::OriginRejected => 403,
            Self::NotFound => 404,
            Self::MethodNotAllowed => 405,
            Self::BodyTooLarge => 413,
            Self::UnsupportedMediaType => 415,
            Self::InvalidField { .. } | Self::InvalidPhases => 422,
            Self::PinNotSet
            | Self::PinAlreadySet
            | Self::RecoveryRequired
            | Self::ClockNotSet
            | Self::ModeOff
            | Self::SolarOff
            | Self::ScheduleOff
            | Self::SolarModeActive
            | Self::ScheduleModeActive
            | Self::VehicleValueUnavailable
            | Self::BoostNotNeeded
            | Self::GateClosed(_)
            | Self::ControllerDisabled
            | Self::TooSoon { .. }
            | Self::OtaUnavailable
            | Self::UpdateInProgress
            | Self::ImageNotConfirmed
            | Self::LimitsNotSet
            | Self::ChargeInProgress
            | Self::ConfirmationRequired
            | Self::VehicleConnected
            | Self::ControllerStateUnknown
            | Self::ConsoleDisabled
            | Self::LinkNotReady
            | Self::ImportNotAllowed
            | Self::ControllerTotalChanged
            | Self::SessionChanging => 409,
            Self::CommandRefused(r) => r.status(),
            Self::TextsTooLong { .. }
            | Self::LimitOutOfRange { .. }
            | Self::DurationOutOfRange { .. }
            | Self::EnergyOutOfRange { .. }
            | Self::SocOutOfRange { .. }
            | Self::RangeOutOfRange { .. }
            | Self::InvalidImage { .. } => 422,
            Self::LengthRequired => 411,
            Self::ImageTooLarge { .. } => 413,
            Self::OutcomeUnknown | Self::StoredApplyPending | Self::SavePending => 504,
            Self::UpgradeRequired => 426,
            Self::LockedOut { .. } => 429,
            Self::Busy
            | Self::StorageError
            | Self::PauseNotConfirmed
            | Self::TooManyClients
            | Self::ScanFailed
            | Self::EnergyLinkNotReady => 503,
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidBody => "invalid_body",
            Self::InvalidField { .. } | Self::InvalidPhases => "invalid_field",
            Self::TextsTooLong { .. } => "texts_too_long",
            Self::Unauthorized => "unauthorized",
            Self::OriginRejected => "origin_rejected",
            Self::NotFound => "not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::BodyTooLarge => "body_too_large",
            Self::UnsupportedMediaType => "unsupported_media_type",
            Self::UpgradeRequired => "upgrade_required",
            Self::WrongPin => "wrong_pin",
            Self::PinNotSet => "pin_not_set",
            Self::PinAlreadySet => "pin_already_set",
            Self::RecoveryRequired => "recovery_required",
            Self::LockedOut { .. } => "locked_out",
            Self::Busy => "busy",
            Self::StorageError => "storage_error",
            Self::LimitOutOfRange { .. } => "limit_out_of_range",
            Self::DurationOutOfRange { .. } => "duration_out_of_range",
            Self::EnergyOutOfRange { .. } => "energy_out_of_range",
            Self::SocOutOfRange { .. } => "soc_out_of_range",
            Self::RangeOutOfRange { .. } => "range_out_of_range",
            Self::VehicleValueUnavailable => "vehicle_value_unavailable",
            Self::ClockNotSet => "clock_not_set",
            Self::ModeOff => "mode_off",
            Self::SolarOff => "solar_off",
            Self::ScheduleOff => "schedule_off",
            Self::SolarModeActive => "solar_mode_active",
            Self::ScheduleModeActive => "schedule_mode_active",
            Self::BoostNotNeeded => "boost_not_needed",
            Self::GateClosed(_) => "gate_closed",
            Self::ControllerDisabled => "controller_disabled",
            Self::TooSoon { .. } => "too_soon",
            Self::OutcomeUnknown => "outcome_unknown",
            Self::StoredApplyPending => "stored_apply_pending",
            Self::PauseNotConfirmed => "pause_not_confirmed",
            Self::TooManyClients => "too_many_clients",
            Self::ScanFailed => "scan_failed",
            Self::LengthRequired => "length_required",
            Self::ImageTooLarge { .. } => "image_too_large",
            Self::PinRequired => "pin_required",
            Self::OtaUnavailable => "ota_unavailable",
            Self::UpdateInProgress => "update_in_progress",
            Self::ImageNotConfirmed => "image_not_confirmed",
            Self::LimitsNotSet => "limits_not_set",
            Self::ChargeInProgress => "charge_in_progress",
            Self::ConfirmationRequired => "confirmation_required",
            Self::VehicleConnected => "vehicle_connected",
            Self::ControllerStateUnknown => "controller_state_unknown",
            Self::InvalidImage { .. } => "invalid_image",
            Self::ConsoleDisabled => "console_disabled",
            Self::LinkNotReady | Self::EnergyLinkNotReady => "link_not_ready",
            Self::ImportNotAllowed => "import_not_allowed",
            Self::ControllerTotalChanged => "controller_total_changed",
            Self::SessionChanging => "session_changing",
            Self::SavePending => "save_pending",
            Self::CommandRefused(_) => "command_refused",
        }
    }

    /// The `Retry-After` header value, in seconds, for a 429.
    pub const fn retry_after_s(self) -> Option<u32> {
        match self {
            Self::LockedOut { retry_after_s } => Some(retry_after_s),
            _ => None,
        }
    }
}

/// A refused PIN check is a 429. A running verification asks the client to retry in 1 s, the
/// smallest `retry_after_s` the contract allows.
impl From<Refused> for ApiError {
    fn from(r: Refused) -> Self {
        match r {
            Refused::Locked { retry_after_s } => Self::LockedOut { retry_after_s },
            Refused::Busy => Self::LockedOut { retry_after_s: 1 },
        }
    }
}

/// The charger's refusal, one to one (design D4): nothing was changed.
impl From<Rejected> for ApiError {
    fn from(r: Rejected) -> Self {
        match r {
            Rejected::LimitOutOfRange { min_ma, max_ma } => {
                Self::LimitOutOfRange { min_ma, max_ma }
            }
            Rejected::DurationOutOfRange { min_s, max_s } => {
                Self::DurationOutOfRange { min_s, max_s }
            }
            Rejected::EnergyOutOfRange { min_wh, max_wh } => {
                Self::EnergyOutOfRange { min_wh, max_wh }
            }
            Rejected::SocOutOfRange { min_pct, max_pct } => {
                Self::SocOutOfRange { min_pct, max_pct }
            }
            Rejected::RangeOutOfRange { unit, min, max } => {
                Self::RangeOutOfRange { unit, min, max }
            }
            Rejected::VehicleValueUnavailable => Self::VehicleValueUnavailable,
            Rejected::ClockNotSet => Self::ClockNotSet,
            Rejected::ModeOff => Self::ModeOff,
            Rejected::SolarOff => Self::SolarOff,
            Rejected::ScheduleOff => Self::ScheduleOff,
            Rejected::BoostNotNeeded => Self::BoostNotNeeded,
            Rejected::GateClosed(gates) => Self::GateClosed(gates),
            Rejected::ControllerDisabled => Self::ControllerDisabled,
            Rejected::TooSoon { retry_after_s } => Self::TooSoon { retry_after_s },
        }
    }
}
