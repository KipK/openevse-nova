//! Errors the guard and the router can produce on their own (design D4). Errors that come from
//! the charger, storage or authorization are rendered by later tasks.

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
    /// 401: an `Authorization` header over its bound.
    Unauthorized,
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
}

impl ApiError {
    pub const fn status(self) -> u16 {
        match self {
            Self::InvalidBody => 400,
            Self::Unauthorized => 401,
            Self::OriginRejected => 403,
            Self::NotFound => 404,
            Self::MethodNotAllowed => 405,
            Self::BodyTooLarge => 413,
            Self::UnsupportedMediaType => 415,
            Self::InvalidField { .. } => 422,
            Self::UpgradeRequired => 426,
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
        }
    }
}
