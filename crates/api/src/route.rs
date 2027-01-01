//! Method + path + body to a [`Call`] (design D1, D3, D4, D5). Pure and total: any bytes yield a
//! call or an [`ApiError`]. [`dispatch`] is the only entry point.
//!
//! A route is one row of `ENDPOINTS`: its method, its path, who may call it, and the function that
//! builds its call. Who may call it is anyone (`OPEN`), an installer session (`SESSION`), or
//! anyone while one of the pages it `needs` is open (`m3-settings-by-subject` D1). A gated route goes
//! through `installer`, `claim_or_installer` or `before_session`, which closes its body until the
//! handler has checked, and gives it the [`Access`] of the row. Any other route is open on the LAN,
//! and its body is read at once; the upload row is the exception, see it.
//!
//! To add a route, add its row, its variant of [`Call`] or [`InstallerCall`], the arm that the firmware
//! then asks for, and its line in the tables of `route/access_tests.rs`, of `tests/http_routes.rs` and of
//! `tests/l2/test_api_routes.py` (at the root of the repository). A write that stores a setting
//! needs one page at most; a read may name every page that shows it.
//!
//! Precedence of refusals (design D4): Host/Origin 403, unknown path 404, wrong method 405, body
//! size 413, media type 415 (writes), then
//! - user routes: body shape 400, range or format 422;
//! - every other route: access control (open pages, PIN state, sessions and lockout, in the
//!   handler), and only then the body, which stays unparsed in a [`Gated`] until the caller presents
//!   a witness from [`crate::auth`].

use core::fmt;
use core::marker::PhantomData;

use config::{
    Bounds, FieldError, Installer, MqttInput, MqttMeasurements, MqttMeasurementsInput,
    MqttSettings, Pages, Secret, SheddingInput, SolarInput, SolarUpdate, SystemInput, VehicleInput,
    VehicleSettings,
};
use evse_core::charger::{Command, LimitValue, WakeOptions};
use evse_core::measurement::Quantity;
use evse_core::screen::DisplayText;
use evse_core::shedding::Settings as Shedding;
use evse_core::status_led;
use rapi::InstallerCommand;

use crate::auth::{Access, Authorized, LoginGate, PinGate};
use crate::controller::{parse_change, Resource};
use crate::dto::{
    AccessRequest, BadgeName, BoostCommand, ConsoleRapiRequest, ConsoleToggle, Empty,
    EnergyImportRequest, EnergyResetRequest, FactoryResetRequest, InputTokenRequest,
    InstallerApPasswordUpdate, InstallerDisplayTextUpdate, InstallerHostNamesUpdate,
    InstallerLedUpdate, InstallerLimitsUpdate, InstallerMeasurementsUpdate, InstallerMqttUpdate,
    InstallerSheddingUpdate, InstallerSolarUpdate, InstallerSystemUpdate, InstallerVehicleUpdate,
    InstallerVoltageUpdate, InstallerWakeUpdate, LoginRequest, ModeCommand, PermanentLimitCommand,
    PinRequest, ReadingNames, RfidUpdate, SessionLimitCommand, TemporaryLimitCommand, Text,
    WifiJoinRequest,
};
use crate::error::ApiError;
use crate::firmware_update;
use crate::guard::{self, HostPolicy};
use crate::input_report::InputReport;
use crate::json;
use crate::mqtt::dispatch::InputGroup;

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

/// A request body that access control has not cleared yet. It can be read only with the witness
/// `W`, so a handler cannot answer 400/422 before access control. `Debug` never shows the body,
/// which may hold a PIN.
pub struct Gated<'a, T, W> {
    body: &'a [u8],
    parse: Parse<'a, T>,
    access: Access,
    witness: PhantomData<fn(&W)>,
}

impl<T, W> Gated<'_, T, W> {
    /// Who may call the route: what [`crate::installer_auth::InstallerAuth::authorize`] asks for.
    pub fn access(&self) -> Access {
        self.access
    }

    /// Yields the action, parsing and validating the body when it has one (400, or 422 for a
    /// well-typed value out of range). A handler cannot reach an installer action without the
    /// witness.
    pub fn open(self, _witness: &W) -> Result<T, ApiError> {
        (self.parse)(self.body)
    }
}

impl<T, W> fmt::Debug for Gated<'_, T, W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Gated(<withheld>)")
    }
}

/// A routed request. User routes carry their parsed payload; every other route carries a [`Gated`],
/// whose witness says who may call it.
#[derive(Debug)]
pub enum Call<'a> {
    GetState,
    GetInfo,
    GetHistory,
    GetSchedule,
    /// Opens to the raw body, for `schedule::put`. Not to the parsed schedule: it must not live
    /// across an await, where it grew the pools of the HTTP tasks until the firmware no longer
    /// linked (`m2-schedule-boost` probe 0.2).
    PutSchedule(Gated<'a, &'a [u8], Authorized>),
    /// A valid upgrade of the event stream.
    Events,
    /// A command for the charger, which checks its values.
    Command(Command),
    Login(Gated<'a, LoginRequest, LoginGate>),
    Logout(Gated<'a, (), Authorized>),
    /// A claimed unit answers 401 without a session whatever the body (design D12).
    SetPin(Gated<'a, PinRequest, PinGate>),
    /// The pages that do not ask for the PIN; `InstallerAuth::set_access` takes it.
    SetAccess(Gated<'a, AccessUpdate, Authorized>),
    /// Issue or revoke the token of the HTTP reports; `InstallerAuth::begin_token_change` takes it.
    ChangeInputToken(Gated<'a, InputTokenRequest, Authorized>),
    /// Readings sent over HTTP; [`crate::input_report::accept`] takes it.
    InputReport(InputReport<'a>),
    /// With the access of its row, for the one check that `answer` makes.
    Installer(InstallerCall<'a>, Access),
    WifiJoin(Gated<'a, WifiJoin, Authorized>),
    PutConsole(Gated<'a, ConsoleToggle, Authorized>),
    ConsoleRapi(Gated<'a, ConsoleRapiRequest, Authorized>),
    Restart(Gated<'a, (), Authorized>),
    FactoryReset(Gated<'a, FactoryReset, Authorized>),
}

/// Answered by `installer_path::answer`, which checks the access once for all of them. The other
/// session routes are in [`Call`]: their module checks for itself.
#[derive(Debug)]
pub enum InstallerCall<'a> {
    GetLimits(Gated<'a, (), Authorized>),
    PutLimits(Gated<'a, Installer, Authorized>),
    GetEnergy(Gated<'a, (), Authorized>),
    ImportEnergy(Gated<'a, EnergyImport, Authorized>),
    ResetEnergy(Gated<'a, (), Authorized>),
    GetSystem(Gated<'a, (), Authorized>),
    GetVoltage(Gated<'a, (), Authorized>),
    GetHostNames(Gated<'a, (), Authorized>),
    /// The settings of the status LEDs (`m4-status-led`).
    GetLed(Gated<'a, (), Authorized>),
    /// Who writes the controller's display (`m4-controller-display`).
    GetDisplayText(Gated<'a, (), Authorized>),
    GetWake(Gated<'a, (), Authorized>),
    /// A partial update of the system record, merged at staging time.
    PutSystem(Gated<'a, SystemUpdate, Authorized>),
    GetMqtt(Gated<'a, (), Authorized>),
    PutMqtt(Gated<'a, MqttUpdate, Authorized>),
    /// The broker certificate (`m6-mqtt-tls`): opens to the body, DER, for
    /// [`crate::mqtt::resource::stage_certificate`].
    PutCertificate(Gated<'a, &'a [u8], Authorized>),
    DeleteCertificate(Gated<'a, (), Authorized>),
    GetMeasurements(Gated<'a, (), Authorized>),
    PutMeasurements(Gated<'a, MeasurementsUpdate, Authorized>),
    GetVehicle(Gated<'a, (), Authorized>),
    /// Like every [`Gated`], it holds the raw body: open it where it is staged, never before an
    /// `.await`.
    PutVehicle(Gated<'a, VehicleUpdate, Authorized>),
    /// Whether a token of the HTTP reports is stored.
    GetInputToken(Gated<'a, (), Authorized>),
    GetShedding(Gated<'a, (), Authorized>),
    PutShedding(Gated<'a, Shedding, Authorized>),
    GetSolar(Gated<'a, (), Authorized>),
    PutSolar(Gated<'a, SolarUpdate, Authorized>),
    /// The validated access-point password (`config::validate_ap_psk`).
    PutApPassword(Gated<'a, Secret<63>, Authorized>),
    WifiScan(Gated<'a, (), Authorized>),
    /// The access settings, the badge names and the addition ([`crate::rfid`]).
    GetRfid(Gated<'a, (), Authorized>),
    PutRfid(Gated<'a, RfidUpdate, Authorized>),
    RemoveBadge(Gated<'a, BadgeName, Authorized>),
    /// Start the wait for a new badge.
    ScanBadge(Gated<'a, BadgeName, Authorized>),
    CancelScan(Gated<'a, (), Authorized>),
    /// `installer/controller`, `.../calibration` or `.../display`: opens to the one asked for.
    GetController(Gated<'a, Resource, Authorized>),
    /// One setting of one of them, or the restart of the controller. The command names its resource
    /// ([`crate::controller::resource_of`]).
    ChangeController(Gated<'a, InstallerCommand, Authorized>),
}

/// What [`installer`] builds from a closed body, and what it makes of it.
trait Routed<'a> {
    fn call(self, access: Access) -> Call<'a>;
}

impl<'a> Routed<'a> for Call<'a> {
    fn call(self, _: Access) -> Call<'a> {
        self
    }
}

impl<'a> Routed<'a> for InstallerCall<'a> {
    fn call(self, access: Access) -> Call<'a> {
        Call::Installer(self, access)
    }
}

/// The broker certificate.
pub const CERTIFICATE_PATH: &[u8] = b"/api/v1/installer/mqtt/certificate";

/// The longest body of a request: the certificate's alone is longer than [`guard::MAX_BODY`].
pub fn body_limit(method: &[u8], path: &[u8]) -> usize {
    if method == b"PUT" && path == CERTIFICATE_PATH {
        guard::MAX_CERTIFICATE_BODY
    } else {
        guard::MAX_BODY
    }
}

/// The event stream: the glue takes no reply buffer for its upgrade.
pub const EVENTS_PATH: &[u8] = b"/api/v1/events";

/// Anyone may call the route, or its handler has its own rule (the login, the input reports).
const OPEN: Option<Access> = None;
/// Always an installer session: the settings of Access, Electrical installation and Safety.
const SESSION: Option<Access> = Some(Access::SESSION);

/// Anyone while one of `pages` is open, else an installer session.
const fn needs(pages: Pages) -> Option<Access> {
    Some(Access::pages(pages))
}

/// Every method and path of the API, with who may call it: the only place they are named, but for
/// what the glue looks for itself: [`EVENTS_PATH`], [`firmware_update::PATH`],
/// [`firmware_update::DOWNLOAD_PATH`] and [`crate::input_report::PATHS`].
const ENDPOINTS: &[Endpoint] = &[
    // Open on the LAN: no constructor. The write of the schedule is not (its page can be closed).
    get(b"/api/v1/state", OPEN, |_, _| Ok(Call::GetState)),
    get(b"/api/v1/info", OPEN, |_, _| Ok(Call::GetInfo)),
    get(b"/api/v1/history", OPEN, |_, _| Ok(Call::GetHistory)),
    get(EVENTS_PATH, OPEN, |r, _| events(r)),
    get(b"/api/v1/schedule", OPEN, |_, _| Ok(Call::GetSchedule)),
    put(b"/api/v1/schedule", needs(Pages::SCHEDULE), |r, access| {
        installer(r, access, Ok, Call::PutSchedule)
    }),
    post(b"/api/v1/commands/mode", OPEN, |r, _| {
        command(r, |c: ModeCommand| Command::SetMode(c.mode.into()))
    }),
    post(b"/api/v1/commands/permanent-limit", OPEN, |r, _| {
        command(r, |c: PermanentLimitCommand| Command::SetPermanentLimit {
            limit_ma: c.limit_ma,
        })
    }),
    post(b"/api/v1/commands/temporary-limit", OPEN, |r, _| {
        command(r, |c: TemporaryLimitCommand| Command::SetTemporaryLimit {
            limit_ma: c.limit_ma,
            duration_s: c.duration_s,
        })
    }),
    post(b"/api/v1/commands/clear-temporary-limit", OPEN, |r, _| {
        command(r, |_: Empty| Command::ClearTemporaryLimit)
    }),
    post(b"/api/v1/commands/session-limit", OPEN, |r, _| {
        session_limit(r)
    }),
    post(b"/api/v1/commands/clear-session-limit", OPEN, |r, _| {
        command(r, |_: Empty| Command::ClearSessionLimit)
    }),
    post(b"/api/v1/commands/pause", OPEN, |r, _| {
        command(r, |_: Empty| Command::Pause)
    }),
    post(b"/api/v1/commands/resume", OPEN, |r, _| {
        command(r, |_: Empty| Command::Resume)
    }),
    post(b"/api/v1/commands/boost", OPEN, |r, _| {
        command(r, |c: BoostCommand| Command::Boost {
            duration_s: c.duration_s,
        })
    }),
    post(b"/api/v1/commands/stop-boost", OPEN, |r, _| {
        command(r, |_: Empty| Command::StopBoost)
    }),
    // The PIN and the session.
    post(b"/api/v1/auth/login", OPEN, |r, _| {
        before_session(r, parse::<LoginRequest>, Call::Login)
    }),
    post(b"/api/v1/auth/logout", SESSION, |r, access| {
        installer(r, access, parse_empty_object, Call::Logout)
    }),
    // Shape only (400): the handler checks the rule of the new PIN (422) once it knows that
    // `current_pin` is there, so a missing field is 400 even with an invalid new PIN (design D5).
    post(b"/api/v1/auth/pin", SESSION, |r, access| {
        claim_or_installer(r, access, parse::<PinRequest>, Call::SetPin)
    }),
    put(b"/api/v1/installer/access", SESSION, |r, access| {
        installer(r, access, parse_access, Call::SetAccess)
    }),
    get(b"/api/v1/installer/input-token", SESSION, |r, access| {
        installer(r, access, ignore_body, InstallerCall::GetInputToken)
    }),
    post(b"/api/v1/installer/input-token", SESSION, |r, access| {
        installer(
            r,
            access,
            parse::<InputTokenRequest>,
            Call::ChangeInputToken,
        )
    }),
    // Of the input token alone, which `input_report::accept` checks: neither a session nor an open page.
    post(b"/api/v1/inputs/measurements", OPEN, |r, _| {
        input_report(r, InputGroup::Measurements)
    }),
    post(b"/api/v1/inputs/vehicle", OPEN, |r, _| {
        input_report(r, InputGroup::Vehicle)
    }),
    // The installer.
    get(b"/api/v1/installer/limits", SESSION, |r, access| {
        installer(r, access, ignore_body, InstallerCall::GetLimits)
    }),
    put(b"/api/v1/installer/limits", SESSION, |r, access| {
        installer(r, access, parse_installer_limits, InstallerCall::PutLimits)
    }),
    get(
        b"/api/v1/installer/energy",
        needs(Pages::ENERGY),
        |r, access| installer(r, access, ignore_body, InstallerCall::GetEnergy),
    ),
    post(
        b"/api/v1/installer/energy/import",
        needs(Pages::ENERGY),
        |r, access| installer(r, access, parse_energy_import, InstallerCall::ImportEnergy),
    ),
    post(
        b"/api/v1/installer/energy/reset",
        needs(Pages::ENERGY),
        |r, access| installer(r, access, parse_energy_reset, InstallerCall::ResetEnergy),
    ),
    get(
        b"/api/v1/installer/system",
        needs(Pages::NETWORK),
        |r, access| installer(r, access, ignore_body, InstallerCall::GetSystem),
    ),
    put(
        b"/api/v1/installer/system",
        needs(Pages::NETWORK),
        |r, access| installer(r, access, parse_system, InstallerCall::PutSystem),
    ),
    get(b"/api/v1/installer/voltage", SESSION, |r, access| {
        installer(r, access, ignore_body, InstallerCall::GetVoltage)
    }),
    put(b"/api/v1/installer/voltage", SESSION, |r, access| {
        installer(r, access, parse_voltage, InstallerCall::PutSystem)
    }),
    get(b"/api/v1/installer/host-names", SESSION, |r, access| {
        installer(r, access, ignore_body, InstallerCall::GetHostNames)
    }),
    put(b"/api/v1/installer/host-names", SESSION, |r, access| {
        installer(r, access, parse_host_names, InstallerCall::PutSystem)
    }),
    get(
        b"/api/v1/installer/led",
        needs(Pages::DISPLAY),
        |r, access| installer(r, access, ignore_body, InstallerCall::GetLed),
    ),
    put(
        b"/api/v1/installer/led",
        needs(Pages::DISPLAY),
        |r, access| installer(r, access, parse_led, InstallerCall::PutSystem),
    ),
    get(
        b"/api/v1/installer/display-text",
        needs(Pages::DISPLAY),
        |r, access| installer(r, access, ignore_body, InstallerCall::GetDisplayText),
    ),
    put(
        b"/api/v1/installer/display-text",
        needs(Pages::DISPLAY),
        |r, access| installer(r, access, parse_display_text, InstallerCall::PutSystem),
    ),
    get(
        b"/api/v1/installer/wake",
        needs(Pages::VEHICLE),
        |r, access| installer(r, access, ignore_body, InstallerCall::GetWake),
    ),
    put(
        b"/api/v1/installer/wake",
        needs(Pages::VEHICLE),
        |r, access| installer(r, access, parse_wake, InstallerCall::PutSystem),
    ),
    get(
        b"/api/v1/installer/mqtt",
        needs(Pages::MQTT),
        |r, access| installer(r, access, ignore_body, InstallerCall::GetMqtt),
    ),
    put(
        b"/api/v1/installer/mqtt",
        needs(Pages::MQTT),
        |r, access| installer(r, access, parse_mqtt, InstallerCall::PutMqtt),
    ),
    // Always a session, while the MQTT page is open too: with a certificate of their own, someone
    // on the network could take the broker's place and receive the password (`m6-mqtt-tls` D4).
    put(CERTIFICATE_PATH, SESSION, |r, access| {
        installer(r, access, Ok, InstallerCall::PutCertificate)
    }),
    delete(CERTIFICATE_PATH, SESSION, |r, access| {
        installer(r, access, ignore_body, InstallerCall::DeleteCertificate)
    }),
    get(
        b"/api/v1/installer/measurements",
        needs(
            Pages::MEASUREMENTS
                .with(Pages::SHEDDING)
                .with(Pages::SOLAR)
                .with(Pages::MQTT),
        ),
        |r, access| installer(r, access, ignore_body, InstallerCall::GetMeasurements),
    ),
    put(
        b"/api/v1/installer/measurements",
        needs(Pages::MEASUREMENTS),
        |r, access| {
            installer(
                r,
                access,
                parse_measurements,
                InstallerCall::PutMeasurements,
            )
        },
    ),
    get(
        b"/api/v1/installer/vehicle",
        needs(Pages::VEHICLE),
        |r, access| installer(r, access, ignore_body, InstallerCall::GetVehicle),
    ),
    put(
        b"/api/v1/installer/vehicle",
        needs(Pages::VEHICLE),
        |r, access| installer(r, access, parse_vehicle, InstallerCall::PutVehicle),
    ),
    get(
        b"/api/v1/installer/shedding",
        needs(Pages::SHEDDING.with(Pages::MEASUREMENTS)),
        |r, access| installer(r, access, ignore_body, InstallerCall::GetShedding),
    ),
    put(
        b"/api/v1/installer/shedding",
        needs(Pages::SHEDDING),
        |r, access| installer(r, access, parse_shedding, InstallerCall::PutShedding),
    ),
    get(
        b"/api/v1/installer/solar",
        needs(Pages::SOLAR.with(Pages::MEASUREMENTS)),
        |r, access| installer(r, access, ignore_body, InstallerCall::GetSolar),
    ),
    put(
        b"/api/v1/installer/solar",
        needs(Pages::SOLAR),
        |r, access| installer(r, access, parse_solar, InstallerCall::PutSolar),
    ),
    put(
        b"/api/v1/installer/ap-password",
        needs(Pages::NETWORK),
        |r, access| installer(r, access, parse_ap_password, InstallerCall::PutApPassword),
    ),
    post(
        b"/api/v1/installer/wifi-scan",
        needs(Pages::NETWORK),
        |r, access| installer(r, access, parse_empty_object, InstallerCall::WifiScan),
    ),
    post(
        b"/api/v1/installer/wifi-join",
        needs(Pages::NETWORK),
        |r, access| installer(r, access, parse_wifi_join, Call::WifiJoin),
    ),
    // The settings of the controller, and its restart. The pages of a write are those of its command
    // (`auth::access_of`).
    get(b"/api/v1/installer/controller", SESSION, |r, access| {
        show(r, access, |_| Ok(Resource::Settings))
    }),
    put(b"/api/v1/installer/controller", SESSION, |r, access| {
        change(r, access, |body| parse_change(body, Resource::Settings))
    }),
    get(
        b"/api/v1/installer/controller/calibration",
        needs(Pages::ENERGY),
        |r, access| show(r, access, |_| Ok(Resource::Calibration)),
    ),
    put(
        b"/api/v1/installer/controller/calibration",
        needs(Pages::ENERGY),
        |r, access| change(r, access, |body| parse_change(body, Resource::Calibration)),
    ),
    get(
        b"/api/v1/installer/controller/display",
        needs(Pages::DISPLAY),
        |r, access| show(r, access, |_| Ok(Resource::Display)),
    ),
    put(
        b"/api/v1/installer/controller/display",
        needs(Pages::DISPLAY),
        |r, access| change(r, access, |body| parse_change(body, Resource::Display)),
    ),
    post(
        b"/api/v1/installer/controller/restart",
        needs(Pages::FIRMWARE),
        |r, access| change(r, access, parse_controller_restart),
    ),
    // The badges and who needs one (`m4-rfid`): of Access, so never open.
    get(b"/api/v1/installer/rfid", SESSION, |r, access| {
        installer(r, access, ignore_body, InstallerCall::GetRfid)
    }),
    put(b"/api/v1/installer/rfid", SESSION, |r, access| {
        installer(r, access, parse::<RfidUpdate>, InstallerCall::PutRfid)
    }),
    post(b"/api/v1/installer/rfid/remove", SESSION, |r, access| {
        installer(r, access, parse::<BadgeName>, InstallerCall::RemoveBadge)
    }),
    post(b"/api/v1/installer/rfid/scan", SESSION, |r, access| {
        installer(r, access, parse::<BadgeName>, InstallerCall::ScanBadge)
    }),
    post(b"/api/v1/installer/rfid/cancel", SESSION, |r, access| {
        installer(r, access, parse_empty_object, InstallerCall::CancelScan)
    }),
    put(b"/api/v1/installer/console", SESSION, |r, access| {
        installer(r, access, parse::<ConsoleToggle>, Call::PutConsole)
    }),
    post(b"/api/v1/installer/console/rapi", SESSION, |r, access| {
        installer(r, access, parse::<ConsoleRapiRequest>, Call::ConsoleRapi)
    }),
    post(
        b"/api/v1/installer/restart",
        needs(Pages::NETWORK.with(Pages::FIRMWARE)),
        |r, access| installer(r, access, parse_empty_object, Call::Restart),
    ),
    post(b"/api/v1/installer/factory-reset", SESSION, |r, access| {
        installer(r, access, parse_factory_reset, Call::FactoryReset)
    }),
    // Streams its body, so `firmware_update::admit` answers it before `dispatch`, with the same
    // access. The row makes a wrong method 405.
    post(
        firmware_update::PATH,
        Some(firmware_update::ACCESS),
        |_, _| Err(ApiError::NotFound),
    ),
    // The same for `firmware_update::admit_download`.
    post(
        firmware_update::DOWNLOAD_PATH,
        Some(firmware_update::ACCESS),
        |_, _| Err(ApiError::NotFound),
    ),
];

/// Builds the call of a request whose path, method, body length and media type are good.
type Build = for<'a> fn(&Request<'a>, Access) -> Result<Call<'a>, ApiError>;

struct Endpoint {
    method: &'static [u8],
    path: &'static [u8],
    access: Option<Access>,
    build: Build,
}

const fn get(path: &'static [u8], access: Option<Access>, build: Build) -> Endpoint {
    Endpoint {
        method: b"GET",
        path,
        access,
        build,
    }
}

const fn post(path: &'static [u8], access: Option<Access>, build: Build) -> Endpoint {
    Endpoint {
        method: b"POST",
        path,
        access,
        build,
    }
}

const fn delete(path: &'static [u8], access: Option<Access>, build: Build) -> Endpoint {
    Endpoint {
        method: b"DELETE",
        path,
        access,
        build,
    }
}

const fn put(path: &'static [u8], access: Option<Access>, build: Build) -> Endpoint {
    Endpoint {
        method: b"PUT",
        path,
        access,
        build,
    }
}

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
    let mut on_path = ENDPOINTS.iter().filter(|e| e.path == path).peekable();
    on_path.peek().ok_or(ApiError::NotFound)?;
    let endpoint = on_path
        .find(|e| e.method == req.method)
        .ok_or(ApiError::MethodNotAllowed)?;
    if req.body.len() > body_limit(endpoint.method, endpoint.path) {
        return Err(ApiError::BodyTooLarge);
    }
    if endpoint.method == b"PUT" && endpoint.path == CERTIFICATE_PATH {
        guard::check_certificate_type(req.content_type)?;
    } else if endpoint.method != b"GET" {
        guard::check_content_type(req.content_type)?;
    }
    // A row that is `OPEN` by mistake, with a gated body, still asks for a session.
    (endpoint.build)(req, endpoint.access.unwrap_or(Access::SESSION))
}

type Parse<'a, T> = fn(&'a [u8]) -> Result<T, ApiError>;

/// Needs `access`: an open page, or an installer session.
fn installer<'a, T, C: Routed<'a>>(
    req: &Request<'a>,
    access: Access,
    parse: Parse<'a, T>,
    call: fn(Gated<'a, T, Authorized>) -> C,
) -> Result<Call<'a>, ApiError> {
    Ok(call(gated(req, access, parse)).call(access))
}

fn show<'a>(
    req: &Request<'a>,
    access: Access,
    resource: Parse<'a, Resource>,
) -> Result<Call<'a>, ApiError> {
    installer(req, access, resource, InstallerCall::GetController)
}

fn change<'a>(
    req: &Request<'a>,
    access: Access,
    parse: Parse<'a, InstallerCommand>,
) -> Result<Call<'a>, ApiError> {
    installer(req, access, parse, InstallerCall::ChangeController)
}

/// First PIN without a session while unclaimed, else an installer session.
fn claim_or_installer<'a, T>(
    req: &Request<'a>,
    access: Access,
    parse: Parse<'a, T>,
    call: fn(Gated<'a, T, PinGate>) -> Call<'a>,
) -> Result<Call<'a>, ApiError> {
    guard::check_authorization_len(req.authorization)?;
    Ok(call(gated(req, access, parse)))
}

/// No session needed (login); the lockout still applies.
fn before_session<'a, T>(
    req: &Request<'a>,
    parse: Parse<'a, T>,
    call: fn(Gated<'a, T, LoginGate>) -> Call<'a>,
) -> Result<Call<'a>, ApiError> {
    guard::check_authorization_len(req.authorization)?;
    Ok(call(gated(req, Access::SESSION, parse)))
}

/// The input token, and only it, whatever the unit and its open pages.
fn input_report<'a>(req: &Request<'a>, group: InputGroup) -> Result<Call<'a>, ApiError> {
    guard::check_authorization_len(req.authorization)?;
    Ok(Call::InputReport(InputReport::new(group, req.body)))
}

/// The body, closed until the handler presents the witness `W`. Only these routes look at
/// `Authorization`; user routes drop it unread (design D8), as an open page does.
fn gated<'a, T, W>(req: &Request<'a>, access: Access, parse: Parse<'a, T>) -> Gated<'a, T, W> {
    Gated {
        body: req.body,
        parse,
        access,
        witness: PhantomData,
    }
}

/// A user command: its body, read at once, then the command it stands for.
fn command<'a, T: json::Read + Default>(
    req: &Request<'a>,
    command: fn(T) -> Command,
) -> Result<Call<'a>, ApiError> {
    parse(req.body).map(command).map(Call::Command)
}

fn events<'a>(req: &Request<'a>) -> Result<Call<'a>, ApiError> {
    if req.websocket_upgrade {
        Ok(Call::Events)
    } else {
        Err(ApiError::UpgradeRequired)
    }
}

/// The one limit that is asked; none or several are 400.
fn session_limit<'a>(req: &Request<'a>) -> Result<Call<'a>, ApiError> {
    let c: SessionLimitCommand = parse(req.body)?;
    let mut asked = [
        c.duration_s.map(LimitValue::DurationS),
        c.energy_wh.map(LimitValue::EnergyWh),
        c.soc_pct.map(LimitValue::SocPct),
        c.range_km.map(LimitValue::RangeKm),
        c.range_mi.map(LimitValue::RangeMi),
    ]
    .into_iter()
    .flatten();
    match (asked.next(), asked.next()) {
        (Some(limit), None) => Ok(Call::Command(Command::SetSessionLimit(limit))),
        _ => Err(ApiError::InvalidBody),
    }
}

/// The part of the system record that a PUT changes, validated by `config`.
/// [`crate::installer::stage_system`] writes it into the stored record, so that the parts of the
/// other routes, the network included (I15), are kept (`m3-settings-by-subject` D9).
#[derive(Clone, Debug)]
pub enum SystemUpdate {
    /// `installer/system`.
    Names {
        hostname: heapless::String<32>,
        sntp_server: heapless::String<64>,
    },
    /// `installer/voltage`.
    Voltage {
        nominal_voltage_mv: u32,
    },
    /// `installer/host-names`.
    ExtraHostNames(heapless::Vec<heapless::String<64>, { config::EXTRA_HOST_NAMES_MAX }>),
    /// `installer/led` applies once stored.
    Led(status_led::Settings),
    Wake(WakeOptions),
    /// `installer/display-text`: like `installer/led`.
    DisplayText {
        text: DisplayText,
        off_at_rest: bool,
    },
}

/// The change of `PUT installer/access`: the pages that will not ask for the password, and the
/// password itself (`m3-settings-by-subject` D6).
#[derive(Debug)]
pub struct AccessUpdate {
    pub open_pages: Pages,
    pub current_pin: Text<32>,
}

/// The MQTT connection settings of a PUT, validated by `config`; `settings.measurements` is
/// empty, the stored part stays. The router knows no device id and reads no record, so these
/// fields wait for [`crate::mqtt::resource::stage_mqtt`]: `settings.password` is empty when the
/// field was absent (`keep_password`: the stored one is kept, against the record as it is when the
/// job is staged), `settings.tls`, `settings.home_assistant` and `settings.accept_commands` likewise (`keep_`
/// flags), and `settings.client_id` is a placeholder when `client_id` was empty
/// (`default_client_id`: `nova-<device id>`).
#[derive(Clone)]
pub struct MqttUpdate {
    pub settings: MqttSettings,
    pub keep_password: bool,
    pub keep_tls: bool,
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
            .field("keep_tls", &self.keep_tls)
            .field("keep_home_assistant", &self.keep_home_assistant)
            .field("keep_accept_commands", &self.keep_accept_commands)
            .field("default_client_id", &self.default_client_id)
            .finish()
    }
}

/// The measurement part of a PUT, validated by `config` as far as it can be alone. An absent
/// `grid_power_limit_topic`, `battery_power_topic`, `solar_power_topic` or `grid_overrun_topic`
/// (the `keep_` flags), `grid_overrun_delay_s` and `http_inputs` are filled in with the stored ones
/// by [`crate::mqtt::resource::stage_measurements`]; until then no input is over HTTP.
#[derive(Clone, Debug)]
pub struct MeasurementsUpdate {
    pub measurements: MqttMeasurements,
    pub keep_power_limit_topic: bool,
    pub keep_battery_power_topic: bool,
    pub keep_solar_power_topic: bool,
    pub keep_overrun_topic: bool,
    /// `None` keeps the stored delay.
    pub overrun_delay_s: Option<u8>,
    /// The mask of the record, and whether the overrun signal is listed.
    pub http_inputs: Option<(u8, bool)>,
}

/// The vehicle settings of a PUT, as [`MeasurementsUpdate`]:
/// [`crate::mqtt::resource::stage_vehicle`] fills in an absent `http_inputs`.
#[derive(Clone, Debug)]
pub struct VehicleUpdate {
    pub settings: VehicleSettings,
    pub http_inputs: Option<u8>,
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

/// Strict JSON ([`crate::json`]), read into the default of `T`, which is given out only when the whole
/// body is good.
pub(crate) fn parse<T: json::Read + Default>(body: &[u8]) -> Result<T, ApiError> {
    let mut value = T::default();
    json::read(body, &mut value).ok_or(ApiError::InvalidBody)?;
    Ok(value)
}

/// For a GET, which has no body to read; the gate still guards the action.
fn ignore_body(_: &[u8]) -> Result<(), ApiError> {
    Ok(())
}

fn parse_empty_object(body: &[u8]) -> Result<(), ApiError> {
    parse::<Empty>(body).map(|_| ())
}

fn parse_controller_restart(body: &[u8]) -> Result<InstallerCommand, ApiError> {
    parse_empty_object(body).map(|()| InstallerCommand::RestartController)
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

/// Valid for `config`, and never stored: the parts of the system record that a PUT does not carry.
const NOT_GIVEN: SystemInput<'static> = SystemInput {
    nominal_voltage_mv: config::DEFAULT_NOMINAL_VOLTAGE_MV,
    hostname: "nova",
    wifi_ssid: "",
    wifi_psk: "",
    sntp_server: "",
    extra_host_names: &[],
};

fn parse_system(body: &[u8]) -> Result<SystemUpdate, ApiError> {
    let r: InstallerSystemUpdate = parse(body)?;
    let system = config::validate_system(&SystemInput {
        hostname: &r.hostname,
        sntp_server: &r.sntp_server,
        ..NOT_GIVEN
    })
    .map_err(invalid_field)?;
    Ok(SystemUpdate::Names {
        hostname: system.hostname,
        sntp_server: system.sntp_server,
    })
}

fn parse_voltage(body: &[u8]) -> Result<SystemUpdate, ApiError> {
    let InstallerVoltageUpdate { nominal_voltage_mv } = parse(body)?;
    config::validate_nominal_voltage(nominal_voltage_mv).map_err(invalid_field)?;
    Ok(SystemUpdate::Voltage { nominal_voltage_mv })
}

fn parse_host_names(body: &[u8]) -> Result<SystemUpdate, ApiError> {
    let r: InstallerHostNamesUpdate = parse(body)?;
    let names: heapless::Vec<&str, { config::EXTRA_HOST_NAMES_MAX }> =
        r.extra_host_names.iter().map(Text::as_str).collect();
    let system = config::validate_system(&SystemInput {
        extra_host_names: &names,
        ..NOT_GIVEN
    })
    .map_err(invalid_field)?;
    Ok(SystemUpdate::ExtraHostNames(system.extra_host_names))
}

fn parse_led(body: &[u8]) -> Result<SystemUpdate, ApiError> {
    let r: InstallerLedUpdate = parse(body)?;
    config::validate_led(r.brightness_pct, r.rest_brightness_pct, r.rest_delay_s)
        .map(SystemUpdate::Led)
        .map_err(invalid_field)
}

fn parse_wake(body: &[u8]) -> Result<SystemUpdate, ApiError> {
    let r: InstallerWakeUpdate = parse(body)?;
    Ok(SystemUpdate::Wake(WakeOptions {
        wake_vehicle: r.wake_vehicle,
        short_charge: r.short_charge,
        manual_start: r.manual_start,
    }))
}

fn parse_display_text(body: &[u8]) -> Result<SystemUpdate, ApiError> {
    let r: InstallerDisplayTextUpdate = parse(body)?;
    DisplayText::parse(&r.display_text)
        .map(|text| SystemUpdate::DisplayText {
            text,
            off_at_rest: r.off_at_rest,
        })
        .ok_or(ApiError::InvalidField {
            field: "display_text",
            min: None,
            max: None,
        })
}

/// Shape (400), then the names of the pages (422): Access, Electrical installation and Safety are as
/// unknown as any other.
fn parse_access(body: &[u8]) -> Result<AccessUpdate, ApiError> {
    let r: AccessRequest = parse(body)?;
    let open_pages = r.open_pages.0.ok_or(ApiError::InvalidField {
        field: "open_pages",
        min: None,
        max: None,
    })?;
    Ok(AccessUpdate {
        open_pages,
        current_pin: r.current_pin,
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
            tls: r.tls.unwrap_or_default(),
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
        keep_tls: r.tls.is_none(),
        keep_home_assistant: r.home_assistant.is_none(),
        keep_accept_commands: r.accept_commands.is_none(),
        default_client_id: r.client_id.is_empty(),
    })
}

/// The `http_inputs` of the resource whose first reading is `first`, as its record holds them; 422
/// for a name that is unknown, twice there or of another resource.
fn http_inputs(names: Option<ReadingNames>, first: Quantity) -> Result<Option<u8>, ApiError> {
    let Some(ReadingNames(set)) = names else {
        return Ok(None);
    };
    set.filter(|set| set >> first.index() << first.index() == *set)
        .and_then(|set| u8::try_from(set >> first.index()).ok())
        .map(Some)
        .ok_or(ApiError::InvalidField {
            field: "http_inputs",
            min: None,
            max: None,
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
        grid_overrun_topic: r.grid_overrun_topic.as_deref().unwrap_or_default(),
    })
    .map_err(invalid_field)?;
    // The record holds the signal apart from the mask of the other readings.
    let signal = 1 << Quantity::GridOverrun.index();
    let names = r.http_inputs.map(|ReadingNames(set)| {
        let listed = set.is_some_and(|set| set & signal != 0);
        (ReadingNames(set.map(|set| set & !signal)), listed)
    });
    let (names, signal_listed) = names.unzip();
    Ok(MeasurementsUpdate {
        measurements,
        keep_power_limit_topic: r.grid_power_limit_topic.is_none(),
        keep_battery_power_topic: r.battery_power_topic.is_none(),
        keep_solar_power_topic: r.solar_power_topic.is_none(),
        keep_overrun_topic: r.grid_overrun_topic.is_none(),
        // Out of the range of the record is out of the bounds too: the store names them.
        overrun_delay_s: r
            .grid_overrun_delay_s
            .map(|s| u8::try_from(s).unwrap_or(u8::MAX)),
        http_inputs: http_inputs(names, Quantity::GridPower)?.zip(signal_listed),
    })
}

/// Shape (400), then the rules that `config` can hold the vehicle settings to alone (422).
fn parse_vehicle(body: &[u8]) -> Result<VehicleUpdate, ApiError> {
    let r: InstallerVehicleUpdate = parse(body)?;
    let settings = config::validate_vehicle(&VehicleInput {
        soc_topic: &r.soc_topic,
        range_topic: &r.range_topic,
        range_unit: &r.range_unit,
        charge_time_left_topic: &r.charge_time_left_topic,
        charge_limit_topic: &r.charge_limit_topic,
    })
    .map_err(invalid_field)?;
    Ok(VehicleUpdate {
        settings,
        http_inputs: http_inputs(r.http_inputs, Quantity::VehicleSoc)?,
    })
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
mod access_tests;
#[cfg(test)]
mod tests;
