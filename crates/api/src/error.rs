//! Errors the guard, the router and the installer authorization produce (design D4). Errors
//! that come from the charger are added by task 3.1. No variant carries a secret.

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
            Self::PinNotSet | Self::PinAlreadySet | Self::RecoveryRequired => 409,
            Self::UpgradeRequired => 426,
            Self::LockedOut { .. } => 429,
            Self::Busy | Self::StorageError => 503,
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
