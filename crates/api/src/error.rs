//! Errors the guard, the router and the installer authorization produce (design D4). Errors
//! that come from the charger are added by task 3.1. No variant carries a secret.

use evse_core::charger::Rejected;
use evse_core::constraints::Gates;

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
    /// 409: a temporary limit needs the wall clock.
    ClockNotSet,
    /// 409: mode Off.
    ModeOff,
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
    /// 503: three WebSocket clients already connected.
    TooManyClients,
}

impl ApiError {
    pub const fn status(self) -> u16 {
        match self {
            Self::InvalidBody => 400,
            Self::Unauthorized | Self::WrongPin => 401,
            Self::OriginRejected => 403,
            Self::NotFound => 404,
            Self::MethodNotAllowed => 405,
            Self::BodyTooLarge => 413,
            Self::UnsupportedMediaType => 415,
            Self::InvalidField { .. } => 422,
            Self::PinNotSet
            | Self::PinAlreadySet
            | Self::RecoveryRequired
            | Self::ClockNotSet
            | Self::ModeOff
            | Self::GateClosed(_)
            | Self::ControllerDisabled
            | Self::TooSoon { .. } => 409,
            Self::LimitOutOfRange { .. } | Self::DurationOutOfRange { .. } => 422,
            Self::OutcomeUnknown | Self::StoredApplyPending => 504,
            Self::UpgradeRequired => 426,
            Self::LockedOut { .. } => 429,
            Self::Busy | Self::StorageError | Self::PauseNotConfirmed | Self::TooManyClients => 503,
        }
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidBody => "invalid_body",
            Self::InvalidField { .. } => "invalid_field",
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
            Self::ClockNotSet => "clock_not_set",
            Self::ModeOff => "mode_off",
            Self::GateClosed(_) => "gate_closed",
            Self::ControllerDisabled => "controller_disabled",
            Self::TooSoon { .. } => "too_soon",
            Self::OutcomeUnknown => "outcome_unknown",
            Self::StoredApplyPending => "stored_apply_pending",
            Self::PauseNotConfirmed => "pause_not_confirmed",
            Self::TooManyClients => "too_many_clients",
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
            Rejected::ClockNotSet => Self::ClockNotSet,
            Rejected::ModeOff => Self::ModeOff,
            Rejected::GateClosed(gates) => Self::GateClosed(gates),
            Rejected::ControllerDisabled => Self::ControllerDisabled,
            Rejected::TooSoon { retry_after_s } => Self::TooSoon { retry_after_s },
        }
    }
}
