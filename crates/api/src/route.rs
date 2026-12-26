//! Method + path + body to a [`Call`] (design D1, D3, D4, D5). Pure and total: any bytes yield a
//! call or an [`ApiError`]. [`dispatch`] is the only entry point.
//!
//! Precedence of refusals (design D4): Host/Origin 403, unknown path 404, wrong method 405, body
//! size 413, media type 415 (writes), then
//! - user routes: body shape 400, range or format 422;
//! - every other route: access control (`Authorization` bound 401 here; sessions, PIN state and
//!   lockout in task 4.x), and only then the body, which stays unparsed in a [`Gated`] until
//!   the caller presents a witness from [`crate::auth`].

use core::fmt;
use core::marker::PhantomData;

use config::{
    Bounds, FieldError, Installer, MqttInput, MqttMeasurements, MqttMeasurementsInput,
    MqttSettings, Secret, SheddingInput, SolarInput, SolarUpdate, SystemConfig, SystemInput,
    VehicleInput, VehicleSettings,
};
use evse_core::charger::LimitValue;
use evse_core::shedding::Settings as Shedding;
use serde::de::DeserializeOwned;

use crate::auth::{Authorized, LoginGate, PinGate};
use crate::dto::{
    BoostCommand, ConsoleRapiRequest, ConsoleToggle, Empty, EnergyImportRequest,
    EnergyResetRequest, FactoryResetRequest, InstallerApPasswordUpdate, InstallerLimitsUpdate,
    InstallerMeasurementsUpdate, InstallerMqttUpdate, InstallerSheddingUpdate,
    InstallerSolarUpdate, InstallerSystemUpdate, InstallerVehicleUpdate, LoginRequest, Mode,
    ModeCommand, PermanentLimitCommand, PinRequest, SessionLimitCommand, TemporaryLimitCommand,
    Text, WifiJoinRequest,
};
use crate::error::ApiError;
use crate::guard::{self, HostPolicy};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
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
#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub method: &'a [u8],
    pub path: &'a [u8],
    /// The raw query string after `?`, empty when there is none. Only the firmware upload reads
    /// it (`confirm=foreign-image`, `firmware_update::parse_query`); every other route ignores it.
    pub query: &'a [u8],
    pub host: Option<&'a [u8]>,
    pub origin: Option<&'a [u8]>,
    pub content_type: Option<&'a [u8]>,
    pub authorization: Option<&'a [u8]>,
    pub websocket_upgrade: bool,
    pub body: &'a [u8],
}

/// `Debug` shows only the lengths of the bearer token and the body, which may hold secrets.
impl fmt::Debug for Request<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("query", &self.query)
            .field("host", &self.host)
            .field("origin", &self.origin)
            .field("content_type", &self.content_type)
            .field("authorization_len", &self.authorization.map(<[u8]>::len))
            .field("websocket_upgrade", &self.websocket_upgrade)
            .field("body_len", &self.body.len())
            .finish()
    }
}

/// Who may call a route (design D10, D12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Open on the LAN.
    User,
    /// No session needed (login); the lockout still applies.
    Open,
    /// Needs an installer session.
    Installer,
    /// First PIN without a session while unclaimed, else an installer session.
    ClaimOrInstaller,
}

/// A request body that access control has not cleared yet. It can be read only with the witness
/// `W`, so a handler cannot answer 400/422 before access control. `Debug` never shows the body,
/// which may hold a PIN.
pub struct Gated<'a, T, W> {
    body: &'a [u8],
    parse: fn(&[u8]) -> Result<T, ApiError>,
    witness: PhantomData<fn(&W)>,
}

impl<T, W> Gated<'_, T, W> {
    /// Yields the action, parsing and validating the body when it has one (400, or 422 for a
    /// well-typed value out of range). A handler cannot reach an installer action without the
    /// witness. TODO(4.x): tie the witness to a per-request lifetime so it cannot outlive its request.
    pub fn open(self, _witness: &W) -> Result<T, ApiError> {
        (self.parse)(self.body)
    }
}

impl<T, W> fmt::Debug for Gated<'_, T, W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Gated(<withheld>)")
    }
}

/// The installer system settings of a PUT, validated by `config`. The document has no Wi-Fi
/// field, so `system.wifi_ssid` and `system.wifi_psk` are empty placeholders that
/// [`crate::installer::stage_system`] always replaces with the stored pair (a PUT never changes
/// the network, I15); likewise `keep_extra_host_names` says `extra_host_names` was absent.
#[derive(Clone)]
pub struct SystemUpdate {
    pub system: SystemConfig,
    pub keep_extra_host_names: bool,
}

impl fmt::Debug for SystemUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SystemUpdate")
            .field("nominal_voltage_mv", &self.system.nominal_voltage_mv)
            .field("hostname", &self.system.hostname)
            .field("sntp_server", &self.system.sntp_server)
            .field("extra_host_names", &self.system.extra_host_names)
            .field("keep_extra_host_names", &self.keep_extra_host_names)
            .finish()
    }
}

/// The MQTT connection settings of a PUT, validated by `config`; `settings.measurements` is
/// empty, the stored part stays. The router knows no device id and reads no record, so these
/// fields wait for [`crate::mqtt::resource::stage_mqtt`]: `settings.password` is empty when the
/// field was absent (`keep_password`: the stored one is kept, against the record as it is when the
/// job is staged), `settings.home_assistant` and `settings.accept_commands` likewise (`keep_`
/// flags), and `settings.client_id` is a placeholder when `client_id` was empty
/// (`default_client_id`: `nova-<device id>`).
#[derive(Clone)]
pub struct MqttUpdate {
    pub settings: MqttSettings,
    pub keep_password: bool,
    pub keep_home_assistant: bool,
    pub keep_accept_commands: bool,
    pub default_client_id: bool,
}

impl fmt::Debug for MqttUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // `MqttSettings` redacts its password.
        f.debug_struct("MqttUpdate")
            .field("settings", &self.settings)
            .field("keep_password", &self.keep_password)
            .field("keep_home_assistant", &self.keep_home_assistant)
            .field("keep_accept_commands", &self.keep_accept_commands)
            .field("default_client_id", &self.default_client_id)
            .finish()
    }
}

/// The measurement part of a PUT, validated by `config` as far as it can be alone. An absent
/// `grid_power_limit_topic`, `battery_power_topic` or `solar_power_topic` (the `keep_` flags) is
/// filled in with the stored one by [`crate::mqtt::resource::stage_measurements`].
#[derive(Clone, Debug)]
pub struct MeasurementsUpdate {
    pub measurements: MqttMeasurements,
    pub keep_power_limit_topic: bool,
    pub keep_battery_power_topic: bool,
    pub keep_solar_power_topic: bool,
}

/// A validated Wi-Fi join body (`POST installer/wifi-join`). `psk` is `None` when the request had
/// none: the stored password, for the stored network only (`wifi_join::admit`, I17). `Secret`
/// redacts its `Debug`, so the password is never formatted (I13).
#[derive(Debug)]
pub struct WifiJoin {
    pub ssid: heapless::String<32>,
    pub psk: Option<Secret<63>>,
}

/// A validated energy import body: the controller's total (Wh) the installer confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnergyImport {
    pub controller_total_wh: u64,
}

/// A confirmed factory-reset request.
#[derive(Debug)]
pub struct FactoryReset {
    pub current_pin: Text<32>,
}

/// A routed request. User routes carry their parsed payload; every other route that has a body
/// carries it [`Gated`]. Charger commands carry plain API-level values;
/// `command::command_of` maps them to `evse-core` commands.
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
    SetSessionLimit(LimitValue),
    ClearSessionLimit,
    Pause,
    Resume,
    /// `duration_s` `None`: until the vehicle is unplugged.
    Boost {
        duration_s: Option<u32>,
    },
    StopBoost,
    GetSchedule,
    /// The raw body, for `schedule::put`. Not the parsed schedule: a `Call` lives across the
    /// awaits of every HTTP task, and a `Schedule` in it grew their pools until the firmware no
    /// longer linked (`m2-schedule-boost` probe 0.2).
    PutSchedule(&'a [u8]),
    Events,
    Login(Gated<'a, LoginRequest, LoginGate>),
    Logout(Gated<'a, (), Authorized>),
    /// A claimed unit answers 401 without a session whatever the body (design D12).
    SetPin(Gated<'a, PinRequest, PinGate>),
    GetInstallerLimits(Gated<'a, (), Authorized>),
    PutInstallerLimits(Gated<'a, Installer, Authorized>),
    /// `GET installer/energy`: answered by `energy::GuRead` and `energy::render_energy`.
    GetInstallerEnergy(Gated<'a, (), Authorized>),
    /// `POST installer/energy/import`: answered by `energy::ImportFlow`.
    ImportEnergy(Gated<'a, EnergyImport, Authorized>),
    /// `POST installer/energy/reset`: the body was checked for its confirmation.
    ResetEnergy(Gated<'a, (), Authorized>),
    GetInstallerSystem(Gated<'a, (), Authorized>),
    PutInstallerSystem(Gated<'a, SystemUpdate, Authorized>),
    GetInstallerMqtt(Gated<'a, (), Authorized>),
    PutInstallerMqtt(Gated<'a, MqttUpdate, Authorized>),
    GetInstallerMeasurements(Gated<'a, (), Authorized>),
    PutInstallerMeasurements(Gated<'a, MeasurementsUpdate, Authorized>),
    GetInstallerVehicle(Gated<'a, (), Authorized>),
    /// Answered by [`crate::mqtt::resource::stage_vehicle`]. Like every [`Gated`], it holds the raw
    /// body: open it where it is staged, never before an `.await`.
    PutInstallerVehicle(Gated<'a, VehicleSettings, Authorized>),
    GetInstallerShedding(Gated<'a, (), Authorized>),
    PutInstallerShedding(Gated<'a, Shedding, Authorized>),
    GetInstallerSolar(Gated<'a, (), Authorized>),
    PutInstallerSolar(Gated<'a, SolarUpdate, Authorized>),
    /// The validated access-point password (`config::validate_ap_psk`).
    PutApPassword(Gated<'a, Secret<63>, Authorized>),
    Restart(Gated<'a, (), Authorized>),
    /// `POST installer/wifi-scan`: answered by `wifi_scan::admit` and the `wifi` task.
    WifiScan(Gated<'a, (), Authorized>),
    /// `POST installer/wifi-join`: answered by `wifi_join::admit` and the `wifi` task.
    WifiJoin(Gated<'a, WifiJoin, Authorized>),
    FactoryReset(Gated<'a, FactoryReset, Authorized>),
    /// `PUT installer/console`: answered by `InstallerAuth::put_console`.
    PutConsole(Gated<'a, ConsoleToggle, Authorized>),
    /// `POST installer/console/rapi`: answered by `InstallerAuth::begin_console_command`, then
    /// the control task.
    ConsoleRapi(Gated<'a, ConsoleRapiRequest, Authorized>),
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
            | Self::SetSessionLimit(_)
            | Self::ClearSessionLimit
            | Self::Pause
            | Self::Resume
            | Self::Boost { .. }
            | Self::StopBoost
            | Self::GetSchedule
            | Self::PutSchedule(_)
            | Self::Events => Access::User,
            Self::Login(_) => Access::Open,
            Self::SetPin(_) => Access::ClaimOrInstaller,
            Self::Logout(_)
            | Self::GetInstallerLimits(_)
            | Self::PutInstallerLimits(_)
            | Self::GetInstallerEnergy(_)
            | Self::ImportEnergy(_)
            | Self::ResetEnergy(_)
            | Self::GetInstallerSystem(_)
            | Self::PutInstallerSystem(_)
            | Self::GetInstallerMqtt(_)
            | Self::PutInstallerMqtt(_)
            | Self::GetInstallerMeasurements(_)
            | Self::PutInstallerMeasurements(_)
            | Self::GetInstallerVehicle(_)
            | Self::PutInstallerVehicle(_)
            | Self::GetInstallerShedding(_)
            | Self::PutInstallerShedding(_)
            | Self::GetInstallerSolar(_)
            | Self::PutInstallerSolar(_)
            | Self::PutApPassword(_)
            | Self::Restart(_)
            | Self::WifiScan(_)
            | Self::WifiJoin(_)
            | Self::FactoryReset(_)
            | Self::PutConsole(_)
            | Self::ConsoleRapi(_) => Access::Installer,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Route {
    State,
    Info,
    Events,
    Mode,
    PermanentLimit,
    TemporaryLimit,
    ClearTemporaryLimit,
    SessionLimit,
    ClearSessionLimit,
    Pause,
    Resume,
    Boost,
    StopBoost,
    Schedule,
    Login,
    Logout,
    Pin,
    InstallerLimits,
    InstallerEnergy,
    EnergyImport,
    EnergyReset,
    InstallerSystem,
    InstallerMqtt,
    InstallerMeasurements,
    InstallerVehicle,
    InstallerShedding,
    InstallerSolar,
    ApPassword,
    Restart,
    WifiScan,
    WifiJoin,
    FactoryReset,
    InstallerConsole,
    ConsoleRapi,
    /// Served outside `dispatch` (it streams its body); listed so that a wrong method is 405.
    Firmware,
}

impl Route {
    fn access(self) -> Access {
        match self {
            Self::State
            | Self::Info
            | Self::Events
            | Self::Mode
            | Self::PermanentLimit
            | Self::TemporaryLimit
            | Self::ClearTemporaryLimit
            | Self::SessionLimit
            | Self::ClearSessionLimit
            | Self::Pause
            | Self::Resume
            | Self::Boost
            | Self::StopBoost
            | Self::Schedule => Access::User,
            Self::Login => Access::Open,
            Self::Pin => Access::ClaimOrInstaller,
            Self::Logout
            | Self::InstallerLimits
            | Self::InstallerEnergy
            | Self::EnergyImport
            | Self::EnergyReset
            | Self::InstallerSystem
            | Self::InstallerMqtt
            | Self::InstallerMeasurements
            | Self::InstallerVehicle
            | Self::InstallerShedding
            | Self::InstallerSolar
            | Self::ApPassword
            | Self::Restart
            | Self::WifiScan
            | Self::WifiJoin
            | Self::FactoryReset
            | Self::InstallerConsole
            | Self::ConsoleRapi
            | Self::Firmware => Access::Installer,
        }
    }
}

const GET: &[Method] = &[Method::Get];
const POST: &[Method] = &[Method::Post];
const PUT: &[Method] = &[Method::Put];
const GET_PUT: &[Method] = &[Method::Get, Method::Put];

/// The event stream: the glue takes no reply buffer for its upgrade.
pub const EVENTS_PATH: &[u8] = b"/api/v1/events";

/// Every path with its route and allowed methods: the only place paths are named.
const ROUTES: &[(&[u8], Route, &[Method])] = &[
    (b"/api/v1/state", Route::State, GET),
    (b"/api/v1/info", Route::Info, GET),
    (EVENTS_PATH, Route::Events, GET),
    (b"/api/v1/commands/mode", Route::Mode, POST),
    (
        b"/api/v1/commands/permanent-limit",
        Route::PermanentLimit,
        POST,
    ),
    (
        b"/api/v1/commands/temporary-limit",
        Route::TemporaryLimit,
        POST,
    ),
    (
        b"/api/v1/commands/clear-temporary-limit",
        Route::ClearTemporaryLimit,
        POST,
    ),
    (b"/api/v1/commands/session-limit", Route::SessionLimit, POST),
    (
        b"/api/v1/commands/clear-session-limit",
        Route::ClearSessionLimit,
        POST,
    ),
    (b"/api/v1/commands/pause", Route::Pause, POST),
    (b"/api/v1/commands/resume", Route::Resume, POST),
    (b"/api/v1/commands/boost", Route::Boost, POST),
    (b"/api/v1/commands/stop-boost", Route::StopBoost, POST),
    (b"/api/v1/schedule", Route::Schedule, GET_PUT),
    (b"/api/v1/auth/login", Route::Login, POST),
    (b"/api/v1/auth/logout", Route::Logout, POST),
    (b"/api/v1/auth/pin", Route::Pin, POST),
    (b"/api/v1/installer/limits", Route::InstallerLimits, GET_PUT),
    (b"/api/v1/installer/energy", Route::InstallerEnergy, GET),
    (
        b"/api/v1/installer/energy/import",
        Route::EnergyImport,
        POST,
    ),
    (b"/api/v1/installer/energy/reset", Route::EnergyReset, POST),
    (b"/api/v1/installer/system", Route::InstallerSystem, GET_PUT),
    (b"/api/v1/installer/mqtt", Route::InstallerMqtt, GET_PUT),
    (
        b"/api/v1/installer/measurements",
        Route::InstallerMeasurements,
        GET_PUT,
    ),
    (
        b"/api/v1/installer/vehicle",
        Route::InstallerVehicle,
        GET_PUT,
    ),
    (
        b"/api/v1/installer/shedding",
        Route::InstallerShedding,
        GET_PUT,
    ),
    (b"/api/v1/installer/solar", Route::InstallerSolar, GET_PUT),
    (b"/api/v1/installer/ap-password", Route::ApPassword, PUT),
    (b"/api/v1/installer/restart", Route::Restart, POST),
    (b"/api/v1/installer/wifi-scan", Route::WifiScan, POST),
    (b"/api/v1/installer/wifi-join", Route::WifiJoin, POST),
    (
        b"/api/v1/installer/factory-reset",
        Route::FactoryReset,
        POST,
    ),
    (b"/api/v1/installer/console", Route::InstallerConsole, PUT),
    (b"/api/v1/installer/console/rapi", Route::ConsoleRapi, POST),
    (b"/api/v1/installer/firmware", Route::Firmware, POST),
];

/// The whole request pipeline in front of the handlers: guard, then route.
pub fn dispatch<'a>(policy: &HostPolicy, req: &Request<'a>) -> Result<Call<'a>, ApiError> {
    guard::check_host_origin(policy, req.host, req.origin)?;
    route(req)
}

/// Routes a request whose Host and Origin were already checked.
fn route<'a>(req: &Request<'a>) -> Result<Call<'a>, ApiError> {
    if req.path.len() > guard::MAX_PATH {
        return Err(ApiError::NotFound);
    }
    let path = req.path.split(|&b| b == b'?').next().unwrap_or_default();
    let &(_, route, methods) = ROUTES
        .iter()
        .find(|(p, _, _)| *p == path)
        .ok_or(ApiError::NotFound)?;
    let method = Method::parse(req.method)
        .filter(|m| methods.contains(m))
        .ok_or(ApiError::MethodNotAllowed)?;
    guard::check_body_len(req.body.len())?;
    if method != Method::Get {
        guard::check_content_type(req.content_type)?;
    }
    // Installer and auth routes read `Authorization`; user routes drop it unread (design D8).
    if route.access() != Access::User {
        guard::check_authorization_len(req.authorization)?;
    }
    build(route, method, req)
}

fn gated<'a, T, W>(req: &Request<'a>, parse: fn(&[u8]) -> Result<T, ApiError>) -> Gated<'a, T, W> {
    Gated {
        body: req.body,
        parse,
        witness: PhantomData,
    }
}

fn build<'a>(route: Route, method: Method, req: &Request<'a>) -> Result<Call<'a>, ApiError> {
    let body = req.body;
    match route {
        Route::State => Ok(Call::GetState),
        Route::Info => Ok(Call::GetInfo),
        Route::Events if req.websocket_upgrade => Ok(Call::Events),
        Route::Events => Err(ApiError::UpgradeRequired),
        Route::Mode => Ok(Call::SetMode(parse::<ModeCommand>(body)?.mode)),
        Route::PermanentLimit => {
            let c: PermanentLimitCommand = parse(body)?;
            Ok(Call::SetPermanentLimit {
                limit_ma: c.limit_ma,
            })
        }
        Route::TemporaryLimit => {
            let c: TemporaryLimitCommand = parse(body)?;
            Ok(Call::SetTemporaryLimit {
                limit_ma: c.limit_ma,
                duration_s: c.duration_s,
            })
        }
        Route::ClearTemporaryLimit => parse::<Empty>(body).map(|_| Call::ClearTemporaryLimit),
        Route::SessionLimit => session_limit(&parse(body)?)
            .map(Call::SetSessionLimit)
            .ok_or(ApiError::InvalidBody),
        Route::ClearSessionLimit => parse::<Empty>(body).map(|_| Call::ClearSessionLimit),
        Route::Pause => parse::<Empty>(body).map(|_| Call::Pause),
        Route::Resume => parse::<Empty>(body).map(|_| Call::Resume),
        Route::Boost => {
            let c: BoostCommand = parse(body)?;
            Ok(Call::Boost {
                duration_s: c.duration_s,
            })
        }
        Route::StopBoost => parse::<Empty>(body).map(|_| Call::StopBoost),
        Route::Schedule => match method {
            Method::Get => Ok(Call::GetSchedule),
            Method::Put => Ok(Call::PutSchedule(body)),
            Method::Post => Err(ApiError::MethodNotAllowed),
        },
        Route::Login => Ok(Call::Login(gated(req, parse::<LoginRequest>))),
        Route::Logout => Ok(Call::Logout(gated(req, parse_empty))),
        Route::Pin => Ok(Call::SetPin(gated(req, parse_pin_request))),
        Route::InstallerLimits => match method {
            Method::Get => Ok(Call::GetInstallerLimits(gated(req, parse_none))),
            Method::Put => Ok(Call::PutInstallerLimits(gated(req, parse_installer_limits))),
            Method::Post => Err(ApiError::MethodNotAllowed),
        },
        Route::InstallerEnergy => Ok(Call::GetInstallerEnergy(gated(req, parse_none))),
        Route::EnergyImport => Ok(Call::ImportEnergy(gated(req, parse_energy_import))),
        Route::EnergyReset => Ok(Call::ResetEnergy(gated(req, parse_energy_reset))),
        Route::InstallerSystem => match method {
            Method::Get => Ok(Call::GetInstallerSystem(gated(req, parse_none))),
            Method::Put => Ok(Call::PutInstallerSystem(gated(req, parse_system))),
            Method::Post => Err(ApiError::MethodNotAllowed),
        },
        Route::InstallerMqtt => match method {
            Method::Get => Ok(Call::GetInstallerMqtt(gated(req, parse_none))),
            Method::Put => Ok(Call::PutInstallerMqtt(gated(req, parse_mqtt))),
            Method::Post => Err(ApiError::MethodNotAllowed),
        },
        Route::InstallerMeasurements => match method {
            Method::Get => Ok(Call::GetInstallerMeasurements(gated(req, parse_none))),
            Method::Put => Ok(Call::PutInstallerMeasurements(gated(
                req,
                parse_measurements,
            ))),
            Method::Post => Err(ApiError::MethodNotAllowed),
        },
        Route::InstallerVehicle => match method {
            Method::Get => Ok(Call::GetInstallerVehicle(gated(req, parse_none))),
            Method::Put => Ok(Call::PutInstallerVehicle(gated(req, parse_vehicle))),
            Method::Post => Err(ApiError::MethodNotAllowed),
        },
        Route::InstallerShedding => match method {
            Method::Get => Ok(Call::GetInstallerShedding(gated(req, parse_none))),
            Method::Put => Ok(Call::PutInstallerShedding(gated(req, parse_shedding))),
            Method::Post => Err(ApiError::MethodNotAllowed),
        },
        Route::InstallerSolar => match method {
            Method::Get => Ok(Call::GetInstallerSolar(gated(req, parse_none))),
            Method::Put => Ok(Call::PutInstallerSolar(gated(req, parse_solar))),
            Method::Post => Err(ApiError::MethodNotAllowed),
        },
        Route::ApPassword => Ok(Call::PutApPassword(gated(req, parse_ap_password))),
        Route::Restart => Ok(Call::Restart(gated(req, parse_empty))),
        Route::WifiScan => Ok(Call::WifiScan(gated(req, parse_empty))),
        Route::WifiJoin => Ok(Call::WifiJoin(gated(req, parse_wifi_join))),
        Route::FactoryReset => Ok(Call::FactoryReset(gated(req, parse_factory_reset))),
        Route::InstallerConsole => Ok(Call::PutConsole(gated(req, parse::<ConsoleToggle>))),
        Route::ConsoleRapi => Ok(Call::ConsoleRapi(gated(req, parse::<ConsoleRapiRequest>))),
        // The upload never goes through `dispatch`: `firmware_update::admit` answers it.
        Route::Firmware => Err(ApiError::NotFound),
    }
}

/// Strict JSON: exactly one value (the codec refuses trailing bytes), escapes decoded into the
/// fixed buffers.
pub(crate) fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, ApiError> {
    serde_json_core::from_slice(body)
        .map(|(value, _)| value)
        .map_err(|_| ApiError::InvalidBody)
}

/// The one limit that is asked; `None` for none or several.
fn session_limit(c: &SessionLimitCommand) -> Option<LimitValue> {
    let mut asked = [
        c.duration_s.map(LimitValue::DurationS),
        c.energy_wh.map(LimitValue::EnergyWh),
        c.soc_pct.map(LimitValue::SocPct),
        c.range_km.map(LimitValue::RangeKm),
        c.range_mi.map(LimitValue::RangeMi),
    ]
    .into_iter()
    .flatten();
    asked.next().filter(|_| asked.next().is_none())
}

/// A GET has no body to read; the gate still guards the action.
fn parse_none(_: &[u8]) -> Result<(), ApiError> {
    Ok(())
}

fn parse_empty(body: &[u8]) -> Result<(), ApiError> {
    parse::<Empty>(body).map(|_| ())
}

/// `config`'s refusal as a 422: value bounds or length bounds, none for a format rule.
pub(crate) fn invalid_field(e: FieldError) -> ApiError {
    let (min, max) = match e.bounds {
        Bounds::Range { min, max } => (u32::try_from(min).ok(), u32::try_from(max).ok()),
        Bounds::Length { min, max } => (u32::try_from(min).ok(), u32::try_from(max).ok()),
        // A fixed set is not a range: it renders as `allowed`, not as `min` and `max`. `phases` is
        // the only field with one; a second one needs its own variant.
        Bounds::OneOf(_) => {
            debug_assert_eq!(e.field, "phases", "a fixed set needs its own variant");
            return ApiError::InvalidPhases;
        }
        Bounds::Format(_) => (None, None),
    };
    ApiError::InvalidField {
        field: e.field,
        min,
        max,
    }
}

/// Shape only (400). The new PIN's rule (422) is checked by the handler once `current_pin` is
/// known to be present, so a missing field is 400 even when the new PIN is also invalid
/// (design D5: 400 before 422).
fn parse_pin_request(body: &[u8]) -> Result<PinRequest, ApiError> {
    parse(body)
}

fn parse_installer_limits(body: &[u8]) -> Result<Installer, ApiError> {
    let r: InstallerLimitsUpdate = parse(body)?;
    // 0 is not an allowed count: a value too wide for `u8` is refused as the same 422.
    let phases = u8::try_from(r.phases).unwrap_or(0);
    config::validate_installer(r.max_current_ma, phases).map_err(invalid_field)
}

/// Shape (400), then `config`'s rules (422).
fn parse_shedding(body: &[u8]) -> Result<Shedding, ApiError> {
    let r: InstallerSheddingUpdate = parse(body)?;
    config::validate_shedding(&SheddingInput {
        enabled: r.enabled,
        power_limit_w: r.power_limit_w,
        current_limit_ma: r.current_limit_ma,
        refresh_delay_s: r.refresh_delay_s,
        fallback: &r.fallback,
        rise_filter_s: r.rise_filter_s,
    })
    .map_err(invalid_field)
}

/// Shape (400), then `config`'s rules (422).
fn parse_solar(body: &[u8]) -> Result<SolarUpdate, ApiError> {
    let r: InstallerSolarUpdate = parse(body)?;
    config::validate_solar(&SolarInput {
        enabled: r.enabled,
        reference: &r.reference,
        accepted_grid_power_w: r.accepted_grid_power_w,
        hold_s: r.hold_s,
        battery: &r.battery,
        refresh_delay_s: r.refresh_delay_s,
    })
    .map_err(invalid_field)
}

fn parse_energy_import(body: &[u8]) -> Result<EnergyImport, ApiError> {
    let r: EnergyImportRequest = parse(body)?;
    Ok(EnergyImport {
        controller_total_wh: r.controller_total_wh,
    })
}

fn parse_energy_reset(body: &[u8]) -> Result<(), ApiError> {
    let r: EnergyResetRequest = parse(body)?;
    if &*r.confirm != "energy-reset" {
        return Err(ApiError::InvalidBody);
    }
    Ok(())
}

fn parse_system(body: &[u8]) -> Result<SystemUpdate, ApiError> {
    let r: InstallerSystemUpdate = parse(body)?;
    let mut names: heapless::Vec<&str, { config::EXTRA_HOST_NAMES_MAX }> = heapless::Vec::new();
    for name in r.extra_host_names.iter().flatten() {
        // Cannot fail: the DTO holds at most as many.
        let _ = names.push(name.as_str());
    }
    // The empty Wi-Fi pair is a placeholder that `config` accepts (no network); `stage_system`
    // replaces it with the stored one.
    let system = config::validate_system(&SystemInput {
        nominal_voltage_mv: r.nominal_voltage_mv,
        hostname: &r.hostname,
        wifi_ssid: "",
        wifi_psk: "",
        sntp_server: &r.sntp_server,
        extra_host_names: &names,
    })
    .map_err(invalid_field)?;
    Ok(SystemUpdate {
        system,
        keep_extra_host_names: r.extra_host_names.is_none(),
    })
}

/// Shape (400), then `config`'s rules (422).
fn parse_mqtt(body: &[u8]) -> Result<MqttUpdate, ApiError> {
    let r: InstallerMqttUpdate = parse(body)?;
    let settings = config::validate_mqtt(
        &MqttInput {
            enabled: r.enabled,
            host: &r.host,
            port: r.port,
            protocol: &r.protocol,
            client_id: &r.client_id,
            user: &r.user,
            password: r.password.as_deref().unwrap_or_default(),
            base_topic: &r.base_topic,
            home_assistant: r.home_assistant.unwrap_or_default(),
            accept_commands: r.accept_commands.unwrap_or_default(),
            measurements: MqttMeasurementsInput::default(),
        },
        [0; 3],
    )
    .map_err(invalid_field)?;
    Ok(MqttUpdate {
        settings,
        keep_password: r.password.is_none(),
        keep_home_assistant: r.home_assistant.is_none(),
        keep_accept_commands: r.accept_commands.is_none(),
        default_client_id: r.client_id.is_empty(),
    })
}

/// Shape (400), then `config`'s rules for the measurement part (422).
fn parse_measurements(body: &[u8]) -> Result<MeasurementsUpdate, ApiError> {
    let r: InstallerMeasurementsUpdate = parse(body)?;
    let measurements = config::validate_mqtt_measurements(&MqttMeasurementsInput {
        grid_power_topic: &r.grid_power_topic,
        grid_current_l1_topic: &r.grid_current_l1_topic,
        grid_current_l2_topic: &r.grid_current_l2_topic,
        grid_current_l3_topic: &r.grid_current_l3_topic,
        grid_voltage_topic: &r.grid_voltage_topic,
        use_retained: r.use_retained,
        grid_power_limit_topic: r.grid_power_limit_topic.as_deref().unwrap_or_default(),
        battery_power_topic: r.battery_power_topic.as_deref().unwrap_or_default(),
        solar_power_topic: r.solar_power_topic.as_deref().unwrap_or_default(),
    })
    .map_err(invalid_field)?;
    Ok(MeasurementsUpdate {
        measurements,
        keep_power_limit_topic: r.grid_power_limit_topic.is_none(),
        keep_battery_power_topic: r.battery_power_topic.is_none(),
        keep_solar_power_topic: r.solar_power_topic.is_none(),
    })
}

/// Shape (400), then the rules that `config` can hold the vehicle settings to alone (422).
fn parse_vehicle(body: &[u8]) -> Result<VehicleSettings, ApiError> {
    let r: InstallerVehicleUpdate = parse(body)?;
    config::validate_vehicle(&VehicleInput {
        soc_topic: &r.soc_topic,
        range_topic: &r.range_topic,
        range_unit: &r.range_unit,
        charge_time_left_topic: &r.charge_time_left_topic,
        charge_limit_topic: &r.charge_limit_topic,
    })
    .map_err(invalid_field)
}

/// Shape (400, which the bounded types give for an over-long value), then the configuration's
/// rules (422), with the password's rules applied to an absent one as to `""`.
fn parse_wifi_join(body: &[u8]) -> Result<WifiJoin, ApiError> {
    let r: WifiJoinRequest = parse(body)?;
    config::validate_wifi_join(&r.wifi_ssid, r.wifi_psk.as_deref().unwrap_or_default())
        .map_err(invalid_field)?;
    // Cannot fail: the bounded types hold at most as many bytes.
    let ssid =
        heapless::String::try_from(r.wifi_ssid.as_str()).map_err(|_| ApiError::InvalidBody)?;
    let psk = match &r.wifi_psk {
        Some(p) => Some(Secret::from_bytes(p.as_bytes()).ok_or(ApiError::InvalidBody)?),
        None => None,
    };
    Ok(WifiJoin { ssid, psk })
}

fn parse_ap_password(body: &[u8]) -> Result<Secret<63>, ApiError> {
    let r: InstallerApPasswordUpdate = parse(body)?;
    config::validate_ap_psk(&r.ap_psk).map_err(invalid_field)?;
    // Cannot fail: validated to at most 63 bytes.
    Secret::from_bytes(r.ap_psk.as_bytes()).ok_or(ApiError::InvalidBody)
}

fn parse_factory_reset(body: &[u8]) -> Result<FactoryReset, ApiError> {
    let r: FactoryResetRequest = parse(body)?;
    if &*r.confirm != "factory-reset" {
        return Err(ApiError::InvalidBody);
    }
    Ok(FactoryReset {
        current_pin: r.current_pin,
    })
}

#[cfg(test)]
mod tests;
