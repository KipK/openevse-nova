//! Method + path + body to a [`Call`] (design D1, D3, D4, D5). Pure and total: any bytes yield a
//! call or an [`ApiError`].
//!
//! Order of refusal: Host/Origin (403), unknown path (404), wrong method (405), body size (413),
//! `Authorization` bound on routes that read it (401), media type (415), body shape (400), then
//! well-typed values outside their range or format (422). Charger, storage and authorization
//! errors come later, from the handlers.

use serde::de::DeserializeOwned;

use crate::dto::{
    Empty, FactoryResetRequest, InstallerLimitsUpdate, InstallerSystemUpdate, LoginRequest, Mode,
    ModeCommand, PermanentLimitCommand, PinRequest, TemporaryLimitCommand,
};
use crate::error::ApiError;
use crate::guard::{self, HostPolicy};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
}

impl Method {
    fn parse(raw: &[u8]) -> Option<Self> {
        match raw {
            b"GET" => Some(Self::Get),
            b"POST" => Some(Self::Post),
            b"PUT" => Some(Self::Put),
            _ => None,
        }
    }
}

/// Plain values taken from one HTTP request by the server glue. `path` has no scheme or host;
/// a query string is allowed and ignored. `websocket_upgrade` is true when the request carries
/// a valid `Upgrade: websocket` handshake.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub method: &'a [u8],
    pub path: &'a [u8],
    pub host: Option<&'a [u8]>,
    pub origin: Option<&'a [u8]>,
    pub content_type: Option<&'a [u8]>,
    pub authorization: Option<&'a [u8]>,
    pub websocket_upgrade: bool,
    pub body: &'a [u8],
}

/// Who may call a route (design D10, D12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Open on the LAN.
    User,
    /// No session needed (login).
    Open,
    /// Needs an installer session.
    Installer,
    /// First PIN without a session while unclaimed, else an installer session.
    ClaimOrInstaller,
}

/// A parsed, shape-checked request. Charger commands carry plain API-level values;
/// TODO(3.1): map them to `evse-core` commands.
#[derive(Debug)]
pub enum Call<'a> {
    GetState,
    GetInfo,
    SetMode(Mode),
    SetPermanentLimit {
        limit_ma: u32,
    },
    SetTemporaryLimit {
        limit_ma: u32,
        duration_s: u32,
    },
    ClearTemporaryLimit,
    Pause,
    Resume,
    Events,
    Login(LoginRequest),
    Logout,
    /// The body is parsed by [`parse_pin_request`] after the session check (design D12): a claimed
    /// unit answers 401 without a session whatever the body.
    SetPin {
        body: &'a [u8],
    },
    GetInstallerLimits,
    PutInstallerLimits(InstallerLimitsUpdate),
    GetInstallerSystem,
    PutInstallerSystem(InstallerSystemUpdate),
    Restart,
    FactoryReset(FactoryResetRequest),
}

impl Call<'_> {
    pub fn access(&self) -> Access {
        match self {
            Self::GetState
            | Self::GetInfo
            | Self::SetMode(_)
            | Self::SetPermanentLimit { .. }
            | Self::SetTemporaryLimit { .. }
            | Self::ClearTemporaryLimit
            | Self::Pause
            | Self::Resume
            | Self::Events => Access::User,
            Self::Login(_) => Access::Open,
            Self::SetPin { .. } => Access::ClaimOrInstaller,
            Self::Logout
            | Self::GetInstallerLimits
            | Self::PutInstallerLimits(_)
            | Self::GetInstallerSystem
            | Self::PutInstallerSystem(_)
            | Self::Restart
            | Self::FactoryReset(_) => Access::Installer,
        }
    }
}

const GET: &[Method] = &[Method::Get];
const POST: &[Method] = &[Method::Post];
const GET_PUT: &[Method] = &[Method::Get, Method::Put];

/// Methods allowed on a path; `None` for an unknown path.
fn allowed_methods(path: &[u8]) -> Option<&'static [Method]> {
    Some(match path {
        b"/api/v1/state" | b"/api/v1/info" | b"/api/v1/events" => GET,
        b"/api/v1/commands/mode"
        | b"/api/v1/commands/permanent-limit"
        | b"/api/v1/commands/temporary-limit"
        | b"/api/v1/commands/clear-temporary-limit"
        | b"/api/v1/commands/pause"
        | b"/api/v1/commands/resume"
        | b"/api/v1/auth/login"
        | b"/api/v1/auth/logout"
        | b"/api/v1/auth/pin"
        | b"/api/v1/installer/restart"
        | b"/api/v1/installer/factory-reset" => POST,
        b"/api/v1/installer/limits" | b"/api/v1/installer/system" => GET_PUT,
        _ => return None,
    })
}

/// The whole request pipeline in front of the handlers: guard, then route.
pub fn dispatch<'a>(policy: &HostPolicy, req: &Request<'a>) -> Result<Call<'a>, ApiError> {
    guard::check_host_origin(policy, req.host, req.origin)?;
    route(req)
}

/// Routes a request whose Host and Origin were already checked.
pub fn route<'a>(req: &Request<'a>) -> Result<Call<'a>, ApiError> {
    if req.path.len() > guard::MAX_PATH {
        return Err(ApiError::NotFound);
    }
    let path = req.path.split(|&b| b == b'?').next().unwrap_or_default();
    let methods = allowed_methods(path).ok_or(ApiError::NotFound)?;
    let method = Method::parse(req.method)
        .filter(|m| methods.contains(m))
        .ok_or(ApiError::MethodNotAllowed)?;
    guard::check_body_len(req.body.len())?;

    // Installer and auth routes read `Authorization`; user routes drop it unread (design D8).
    if !path.starts_with(b"/api/v1/commands/") && !USER_GETS.contains(&path) {
        guard::check_authorization_len(req.authorization)?;
    }
    if method == Method::Get {
        return get_call(path, req.websocket_upgrade);
    }
    post_put_call(path, req)
}

const USER_GETS: &[&[u8]] = &[b"/api/v1/state", b"/api/v1/info", b"/api/v1/events"];

fn get_call<'a>(path: &[u8], websocket_upgrade: bool) -> Result<Call<'a>, ApiError> {
    match path {
        b"/api/v1/state" => Ok(Call::GetState),
        b"/api/v1/info" => Ok(Call::GetInfo),
        b"/api/v1/events" if websocket_upgrade => Ok(Call::Events),
        b"/api/v1/events" => Err(ApiError::UpgradeRequired),
        b"/api/v1/installer/limits" => Ok(Call::GetInstallerLimits),
        _ => Ok(Call::GetInstallerSystem),
    }
}

fn post_put_call<'a>(path: &[u8], req: &Request<'a>) -> Result<Call<'a>, ApiError> {
    guard::check_content_type(req.content_type)?;
    let body = req.body;
    match path {
        b"/api/v1/commands/mode" => Ok(Call::SetMode(parse::<ModeCommand>(body)?.mode)),
        b"/api/v1/commands/permanent-limit" => {
            let c: PermanentLimitCommand = parse(body)?;
            Ok(Call::SetPermanentLimit {
                limit_ma: c.limit_ma,
            })
        }
        b"/api/v1/commands/temporary-limit" => {
            let c: TemporaryLimitCommand = parse(body)?;
            Ok(Call::SetTemporaryLimit {
                limit_ma: c.limit_ma,
                duration_s: c.duration_s,
            })
        }
        b"/api/v1/commands/clear-temporary-limit" => empty(body, Call::ClearTemporaryLimit),
        b"/api/v1/commands/pause" => empty(body, Call::Pause),
        b"/api/v1/commands/resume" => empty(body, Call::Resume),
        b"/api/v1/auth/login" => Ok(Call::Login(parse(body)?)),
        b"/api/v1/auth/logout" => empty(body, Call::Logout),
        b"/api/v1/auth/pin" => Ok(Call::SetPin { body }),
        b"/api/v1/installer/limits" => {
            let r: InstallerLimitsUpdate = parse(body)?;
            check_range("max_current_ma", r.max_current_ma, 6000, 80000)?;
            Ok(Call::PutInstallerLimits(r))
        }
        b"/api/v1/installer/system" => {
            let r: InstallerSystemUpdate = parse(body)?;
            check_system(&r)?;
            Ok(Call::PutInstallerSystem(r))
        }
        b"/api/v1/installer/restart" => empty(body, Call::Restart),
        // The remaining route; `allowed_methods` admits nothing else.
        _ => {
            let r: FactoryResetRequest = parse(body)?;
            if r.confirm.as_str() != "factory-reset" {
                return Err(ApiError::InvalidBody);
            }
            Ok(Call::FactoryReset(r))
        }
    }
}

/// Shape and format of a `/auth/pin` body (400, or 422 for a new PIN that cannot be valid).
/// Called by the auth layer after the session check.
pub fn parse_pin_request(body: &[u8]) -> Result<PinRequest, ApiError> {
    let r: PinRequest = parse(body)?;
    check_new_pin(r.new_pin.as_str())?;
    Ok(r)
}

fn empty<'a>(body: &[u8], call: Call<'a>) -> Result<Call<'a>, ApiError> {
    parse::<Empty>(body).map(|_| call)
}

/// Strict JSON: one value, only whitespace after it. Escapes decode into the fixed buffers.
fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, ApiError> {
    let (value, used) = serde_json_core::from_slice(body).map_err(|_| ApiError::InvalidBody)?;
    if body[used..].iter().all(u8::is_ascii_whitespace) {
        Ok(value)
    } else {
        Err(ApiError::InvalidBody)
    }
}

fn is_printable_ascii(s: &str) -> bool {
    s.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

fn invalid(field: &'static str, min: u32, max: u32) -> ApiError {
    ApiError::InvalidField {
        field,
        min: Some(min),
        max: Some(max),
    }
}

fn check_range(field: &'static str, value: u32, min: u32, max: u32) -> Result<(), ApiError> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(invalid(field, min, max))
    }
}

/// 6 to 32 printable ASCII characters (design D11). The 32-byte upper bound is already a 400.
fn check_new_pin(pin: &str) -> Result<(), ApiError> {
    if pin.len() >= 6 && is_printable_ascii(pin) {
        Ok(())
    } else {
        Err(invalid("new_pin", 6, 32))
    }
}

/// Format rules the contract states for the system resource; `config` validates again on write.
fn check_system(r: &InstallerSystemUpdate) -> Result<(), ApiError> {
    check_range("nominal_voltage_mv", r.nominal_voltage_mv, 100_000, 260_000)?;
    let label = r.hostname.as_bytes();
    let edge_ok = |b: Option<&u8>| b.is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    let hostname_ok = edge_ok(label.first())
        && edge_ok(label.last())
        && label
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !hostname_ok {
        return Err(invalid("hostname", 1, 32));
    }
    match &r.wifi_psk {
        Some(psk) if !psk.is_empty() && !(psk.len() >= 8 && is_printable_ascii(psk)) => {
            Err(invalid("wifi_psk", 8, 63))
        }
        _ => Ok(()),
    }
}
