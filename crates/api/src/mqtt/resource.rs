//! The installer MQTT and measurements resources (change `m2-mqtt-client`, design D3, D4, D7;
//! `m2-measurements-page` D2, D3): `GET` and `PUT` of `installer/mqtt` (the connection and its
//! status) and of `installer/measurements` (the topics and their readings), two parts of one
//! record; and `installer/vehicle` (`m3-vehicle-data` D6), a record of its own that shares their job
//! slot. Sans-IO like the other installer resources: the glue passes the config
//! manager and the monotonic `now_ms`.
//!
//! **Staging** ([`stage_mqtt`], [`stage_measurements`]) runs in the task that owns the manager,
//! merges what the router could not know (the kept password, the default client id, the kept
//! limit, battery power and solar power topics) against the record as it is at that moment, and hands one job to the manager,
//! which keeps the other part. The verdict is the next MQTT completion ([`mqtt_result`]): the
//! manager refuses a second MQTT job until the first ends, so it cannot be another PUT's.
//! Applying (`ReadingCells::settings_changed`, the task signal) is the applier's, on
//! `Completion::MqttStored`, not the handler's (D7, I3). So are [`stage_vehicle`],
//! `Completion::VehicleStored` and `ReadingCells::vehicle_changed`.
//!
//! **Status source.** The MQTT task fills one [`SessionStatus`] (plain data, core 0); the
//! readings and counters come from the shared [`ReadingCells`]. Ages are computed here, from the
//! one monotonic clock both sides use, saturating at 0 so a reading never has a negative age.
//!
//! **Secrets.** The password is never rendered: the wire document has no field that could hold it, only
//! `password_set`.

use config::{Completion, ConfigManager, MqttSettings, VehicleSettings};
use evse_core::measurement::{PayloadError, Quantity, RawReading, Received};
use serde::Serialize;

use crate::error::ApiError;
use crate::installer::{resetting, stage_error};
use crate::mqtt::dispatch::{http_bits, meter_http_bits, ReadingCells};
use crate::mqtt::reconnect::ErrorKind;
use crate::queue::Slots;
use crate::render::{self, BufferFull, Reply};
use crate::route::{MeasurementsUpdate, MqttUpdate, VehicleUpdate};

/// Where the MQTT task is (design D3). `yielded`: a firmware upload ended the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    Disabled,
    WaitingNetwork,
    Connecting,
    Connected,
    Backoff,
    Yielded,
}

impl ConnectionState {
    pub fn as_str(self) -> &'static str {
        names!(self, ConnectionState {
            Disabled => "disabled",
            WaitingNetwork => "waiting_network",
            Connecting => "connecting",
            Connected => "connected",
            Backoff => "backoff",
            Yielded => "yielded",
        })
    }
}

/// What the MQTT task reports for the status block. Times are monotonic ms, the clock of
/// `RawReading::received`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionStatus {
    pub state: ConnectionState,
    /// The last error and when it happened.
    pub last_error: Option<(ErrorKind, u64)>,
    /// When the current session was established; read only while `state` is `Connected`.
    pub connected_since_ms: Option<u64>,
    /// The broker refused this session's command topic (m3-mqtt-discovery D5); read only while
    /// `state` is `Connected`.
    pub commands_refused: bool,
    /// The vehicle topics that the broker refused, or did not answer for, in this session, one bit
    /// per [`Quantity::index`], until a message comes on the topic; read only while `state` is
    /// `Connected`.
    pub vehicle_refused: u16,
}

impl SessionStatus {
    /// Disabled, no error: the state at boot before the task has run.
    pub const fn new() -> Self {
        SessionStatus {
            state: ConnectionState::Disabled,
            last_error: None,
            connected_since_ms: None,
            commands_refused: false,
            vehicle_refused: 0,
        }
    }
}

impl Default for SessionStatus {
    fn default() -> Self {
        Self::new()
    }
}

/// What a handler renders: the stored settings and the live status.
pub struct MqttView<'a> {
    pub settings: &'a MqttSettings,
    pub session: SessionStatus,
    pub cells: &'a ReadingCells,
    pub now_ms: u64,
    /// A broker certificate is stored, a damaged one included.
    pub certificate_set: bool,
}

/// [`MqttView`] for the vehicle settings.
pub struct VehicleResource<'a> {
    pub settings: &'a VehicleSettings,
    pub session: SessionStatus,
    pub cells: &'a ReadingCells,
    pub now_ms: u64,
}

const fn error_name(e: ErrorKind) -> &'static str {
    match e {
        ErrorKind::Dns => "dns",
        ErrorKind::Tcp => "tcp",
        ErrorKind::Timeout => "timeout",
        ErrorKind::RefusedAuth => "refused_auth",
        ErrorKind::Refused => "refused",
        ErrorKind::Protocol => "protocol",
        ErrorKind::NoMemory => "no_memory",
        ErrorKind::TlsCertificate => "tls_certificate",
        ErrorKind::TlsHandshake => "tls_handshake",
        ErrorKind::ClockNotSet => "clock_not_set",
    }
}

const fn payload_error_name(e: PayloadError) -> &'static str {
    match e {
        PayloadError::TooLong => "too_long",
        PayloadError::NotANumber => "not_a_number",
        PayloadError::OutOfRange => "out_of_range",
        PayloadError::Unavailable => "unavailable",
    }
}

/// The name of a reading in its resource, and in the `http_inputs` of that resource.
pub(crate) fn reading_name(quantity: Quantity) -> &'static str {
    names!(quantity, Quantity {
        GridPower => "grid_power",
        GridCurrentL1 => "grid_current_l1",
        GridCurrentL2 => "grid_current_l2",
        GridCurrentL3 => "grid_current_l3",
        GridVoltage => "grid_voltage",
        GridPowerLimit => "grid_power_limit",
        BatteryPower => "battery_power",
        SolarPower => "solar_power",
        GridOverrun => "grid_overrun",
        VehicleSoc => "soc",
        VehicleRange => "range",
        VehicleChargeTimeLeft => "charge_time_left",
        VehicleChargeLimit => "charge_limit",
    })
}

/// As many as one resource has readings.
type InputNames = heapless::Vec<&'static str, { Quantity::COUNT - Quantity::VEHICLE.len() }>;

/// The `http_inputs` of a record as its document lists them: the names of the bits of `set`.
fn http_input_names(set: u16) -> InputNames {
    let selected = |q: &Quantity| set & (1 << q.index()) != 0;
    let quantities = Quantity::ALL.into_iter().filter(selected);
    quantities.map(reading_name).collect()
}

/// `PUT installer/mqtt`, run by the task that owns `config`: the router's connection settings,
/// with the stored password and options each kept when their field was absent and the default
/// client id when it was empty. The stored measurements stay (422 `base_topic` if it would cover
/// one of their topics).
/// 503 `busy` during a factory reset or while another MQTT job is staged; 409
/// `image_not_confirmed` before the image mark (nothing queued); after them, 422 `password` when a
/// kept password would be left without a user, would go to another host or port than the one it
/// was typed for (`m3-settings-by-subject` D11), or would go in clear once `tls` is turned off
/// (`m6-mqtt-tls` D4).
pub fn stage_mqtt(
    config: &mut ConfigManager,
    slots: &Slots,
    update: MqttUpdate,
    device_id: [u8; 3],
) -> Result<(), ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    let MqttUpdate {
        mut settings,
        keep_password,
        keep_tls,
        keep_home_assistant,
        keep_accept_commands,
        default_client_id,
    } = update;
    config.mqtt_stage_allowed().map_err(stage_error)?;
    if default_client_id {
        settings.client_id = MqttSettings::fail_safe(device_id).client_id;
    }
    if keep_tls {
        settings.tls = config.mqtt().tls;
    }
    if keep_password {
        let stored = config.mqtt();
        let moved = settings.host != stored.host || settings.port != stored.port;
        // Nor in clear to a broker that had it encrypted (`m6-mqtt-tls` D4).
        let uncovered = stored.tls && !settings.tls;
        if (moved || uncovered) && stored.password.is_set() {
            return Err(ApiError::InvalidField {
                field: "password",
                min: None,
                max: None,
            });
        }
        // With an empty user, the manager's own encode check refuses it.
        settings.password = stored.password.clone();
    }
    if keep_home_assistant {
        settings.home_assistant = config.mqtt().home_assistant;
    }
    if keep_accept_commands {
        settings.accept_commands = config.mqtt().accept_commands;
    }
    config.stage_mqtt_connection(settings).map_err(stage_error)
}

/// `PUT installer/measurements`, run by the task that owns `config`: the router's topics, with
/// the stored dynamic power limit, battery power, solar power and overrun signal topics, the delay
/// of the signal and `http_inputs` each kept when their field was absent. The stored connection
/// stays. Refused as [`stage_mqtt`] is (503, 409), then 422 naming a topic under the base topic or
/// equal to a kept one, `http_inputs` for one that has a topic, `grid_overrun_delay_s` outside its
/// bounds, or `texts_too_long`.
pub fn stage_measurements(
    config: &mut ConfigManager,
    slots: &Slots,
    update: MeasurementsUpdate,
) -> Result<(), ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    let MeasurementsUpdate {
        mut measurements,
        keep_power_limit_topic,
        keep_battery_power_topic,
        keep_solar_power_topic,
        keep_overrun_topic,
        overrun_delay_s,
        http_inputs,
    } = update;
    let stored = &config.mqtt().measurements;
    if keep_power_limit_topic {
        measurements
            .grid_power_limit_topic
            .clone_from(&stored.grid_power_limit_topic);
    }
    if keep_battery_power_topic {
        measurements
            .battery_power_topic
            .clone_from(&stored.battery_power_topic);
    }
    if keep_solar_power_topic {
        measurements
            .solar_power_topic
            .clone_from(&stored.solar_power_topic);
    }
    let signal = &mut measurements.overrun;
    if keep_overrun_topic {
        signal.topic.clone_from(&stored.overrun.topic);
    }
    signal.delay_s = overrun_delay_s.unwrap_or(stored.overrun.delay_s);
    (measurements.http_inputs, signal.http) =
        http_inputs.unwrap_or((stored.http_inputs, stored.overrun.http));
    config
        .stage_mqtt_measurements(measurements)
        .map_err(stage_error)
}

/// `PUT installer/vehicle`, run by the task that owns `config`: the whole record, with the stored
/// `http_inputs` kept when the field was absent. Refused as [`stage_mqtt`] is (503, 409), then 422
/// naming a topic under the stored base topic or equal to one of the measurements, or `http_inputs`
/// for one that has a topic.
pub fn stage_vehicle(
    config: &mut ConfigManager,
    slots: &Slots,
    update: VehicleUpdate,
) -> Result<(), ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    let VehicleUpdate {
        mut settings,
        http_inputs,
    } = update;
    settings.http_inputs = http_inputs.unwrap_or(config.vehicle().http_inputs);
    config.stage_vehicle(settings).map_err(stage_error)
}

/// A certificate with a key that Nova can use, from [`check_certificate`] only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsableCertificate<'a>(&'a [u8]);

/// 422 `certificate` for what is not one certificate (DER) with a key that Nova can use. To be
/// called before the configuration is taken: the check of a P-256 key is too long for a critical
/// section, which stops both cores.
pub fn check_certificate(der: &[u8]) -> Result<UsableCertificate<'_>, ApiError> {
    if tls_client::usable_certificate(der) {
        Ok(UsableCertificate(der))
    } else {
        Err(ApiError::InvalidField {
            field: "certificate",
            min: None,
            max: None,
        })
    }
}

/// `PUT installer/mqtt/certificate` with the checked certificate, or `DELETE` with `None`, run by
/// the task that owns `config`. Refused as [`stage_mqtt`] is (503, 409), then 503 `storage_error`
/// without a sector for it, and 503 `busy` without memory. The verdict is an MQTT completion
/// ([`mqtt_result`]).
pub fn stage_certificate(
    config: &mut ConfigManager,
    slots: &Slots,
    certificate: Option<UsableCertificate<'_>>,
) -> Result<(), ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    config
        .stage_certificate(certificate.map(|c| c.0))
        .map_err(stage_error)
}

/// Whether `completion` acts as a change of the MQTT settings, for the applier: new revision,
/// readings cleared, session ended. A certificate does also when its store failed, for the former
/// one may be erased (`m6-mqtt-tls` D3).
pub fn ends_the_session(completion: &Completion) -> bool {
    matches!(
        completion,
        Completion::MqttStored | Completion::CertificateStored | Completion::CertificateRefused
    )
}

/// The outcome of a staged PUT of any of the three resources, from the manager's completions; `None`
/// for others.
pub fn mqtt_result(completion: &Completion) -> Option<Result<(), ApiError>> {
    match completion {
        Completion::MqttStored | Completion::VehicleStored | Completion::CertificateStored => {
            Some(Ok(()))
        }
        Completion::MqttRefused | Completion::VehicleRefused | Completion::CertificateRefused => {
            Some(Err(ApiError::StorageError))
        }
        _ => None,
    }
}

#[derive(Serialize)]
struct ReadingDoc {
    #[serde(skip_serializing_if = "Option::is_none")]
    value_milli: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'static str>,
    age_ms: u64,
    /// The message was a broker's replay: `age_ms` is the age of its receipt, not of the
    /// measurement (D11).
    retained: bool,
}

#[derive(Serialize)]
struct ReadingsDoc {
    grid_power: Option<ReadingDoc>,
    grid_current_l1: Option<ReadingDoc>,
    grid_current_l2: Option<ReadingDoc>,
    grid_current_l3: Option<ReadingDoc>,
    grid_voltage: Option<ReadingDoc>,
    grid_power_limit: Option<ReadingDoc>,
    battery_power: Option<ReadingDoc>,
    solar_power: Option<ReadingDoc>,
    grid_overrun: Option<ReadingDoc>,
}

#[derive(Serialize)]
struct DroppedDoc {
    retained: u32,
    unknown_topic: u32,
    oversized: u32,
}

#[derive(Serialize)]
struct StatusDoc {
    state: &'static str,
    last_error: Option<&'static str>,
    last_error_age_ms: Option<u64>,
    connected_for_ms: Option<u64>,
    commands_refused: bool,
    dropped: DroppedDoc,
}

/// Body of `GET` and `PUT installer/mqtt`. No field can hold the password.
#[derive(Serialize)]
struct MqttDoc<'a> {
    enabled: bool,
    host: &'a str,
    port: u16,
    protocol: &'static str,
    client_id: &'a str,
    user: &'a str,
    password_set: bool,
    base_topic: &'a str,
    tls: bool,
    certificate_set: bool,
    home_assistant: bool,
    accept_commands: bool,
    status: StatusDoc,
}

/// Body of `GET` and `PUT installer/measurements`.
#[derive(Serialize)]
struct MeasurementsDoc<'a> {
    grid_power_topic: &'a str,
    grid_current_l1_topic: &'a str,
    grid_current_l2_topic: &'a str,
    grid_current_l3_topic: &'a str,
    grid_voltage_topic: &'a str,
    grid_power_limit_topic: &'a str,
    battery_power_topic: &'a str,
    solar_power_topic: &'a str,
    grid_overrun_topic: &'a str,
    grid_overrun_delay_s: u8,
    use_retained: bool,
    http_inputs: InputNames,
    mqtt_state: &'static str,
    readings: ReadingsDoc,
}

#[derive(Serialize)]
struct VehicleReadingsDoc {
    soc: Option<ReadingDoc>,
    range: Option<ReadingDoc>,
    charge_time_left: Option<ReadingDoc>,
    charge_limit: Option<ReadingDoc>,
}

/// Body of `GET` and `PUT installer/vehicle`.
#[derive(Serialize)]
struct VehicleDoc<'a> {
    soc_topic: &'a str,
    range_topic: &'a str,
    range_unit: &'static str,
    charge_time_left_topic: &'a str,
    charge_limit_topic: &'a str,
    http_inputs: InputNames,
    mqtt_state: &'static str,
    readings: VehicleReadingsDoc,
    refused: heapless::Vec<&'static str, { Quantity::VEHICLE.len() }>,
}

fn reading_doc(r: Option<RawReading>, now_ms: u64) -> Option<ReadingDoc> {
    let r = r?;
    let (value_milli, error) = match r.value_milli() {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(payload_error_name(e))),
    };
    let (at_ms, retained) = match r.received() {
        Received::Live { at_ms } => (at_ms, false),
        Received::Retained { at_ms } => (at_ms, true),
    };
    Some(ReadingDoc {
        value_milli,
        error,
        age_ms: now_ms.saturating_sub(at_ms),
        retained,
    })
}

fn status_doc(v: &MqttView<'_>) -> StatusDoc {
    let s = &v.session;
    let counters = v.cells.counters();
    let age = |at: u64| v.now_ms.saturating_sub(at);
    StatusDoc {
        state: s.state.as_str(),
        last_error: s.last_error.map(|(e, _)| error_name(e)),
        last_error_age_ms: s.last_error.map(|(_, at)| age(at)),
        connected_for_ms: s
            .connected_since_ms
            .filter(|_| s.state == ConnectionState::Connected)
            .map(age),
        commands_refused: s.commands_refused && s.state == ConnectionState::Connected,
        dropped: DroppedDoc {
            retained: counters.retained_dropped,
            unknown_topic: counters.unknown_topic,
            oversized: counters.oversized,
        },
    }
}

fn readings_doc(v: &MqttView<'_>) -> ReadingsDoc {
    // One snapshot for all the readings: a settings change cannot fall between two of them.
    let readings = v.cells.snapshot().readings;
    let reading = |q: Quantity| reading_doc(readings[q.index()], v.now_ms);
    ReadingsDoc {
        grid_power: reading(Quantity::GridPower),
        grid_current_l1: reading(Quantity::GridCurrentL1),
        grid_current_l2: reading(Quantity::GridCurrentL2),
        grid_current_l3: reading(Quantity::GridCurrentL3),
        grid_voltage: reading(Quantity::GridVoltage),
        grid_power_limit: reading(Quantity::GridPowerLimit),
        battery_power: reading(Quantity::BatteryPower),
        solar_power: reading(Quantity::SolarPower),
        grid_overrun: reading(Quantity::GridOverrun),
    }
}

/// `GET installer/mqtt`, and the 200 of a stored PUT: the settings as stored, the password
/// only as set or not, and the status.
pub fn render_mqtt(view: &MqttView<'_>, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let m = view.settings;
    let doc = MqttDoc {
        enabled: m.enabled,
        host: &m.host,
        port: m.port,
        protocol: m.protocol.as_str(),
        client_id: &m.client_id,
        user: &m.user,
        password_set: m.password_set(),
        base_topic: &m.base_topic,
        tls: m.tls,
        certificate_set: view.certificate_set,
        home_assistant: m.home_assistant,
        accept_commands: m.accept_commands,
        status: status_doc(view),
    };
    render::json(200, &doc, buf)
}

/// The answer of a PUT: the stored document once the write is done, or the error. `view` is read
/// after the verdict, so it shows what was stored.
pub fn render_put_mqtt(
    result: Result<(), ApiError>,
    view: &MqttView<'_>,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    match result {
        Ok(()) => render_mqtt(view, buf),
        Err(e) => render::error(e, buf),
    }
}

/// Body of `PUT` and `DELETE installer/mqtt/certificate`.
#[derive(Serialize)]
struct CertificateDoc {
    certificate_set: bool,
}

/// The answer of a certificate PUT or DELETE once the job is done, or the error.
pub fn render_certificate(
    result: Result<(), ApiError>,
    certificate_set: bool,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    match result {
        Ok(()) => render::json(200, &CertificateDoc { certificate_set }, buf),
        Err(e) => render::error(e, buf),
    }
}

/// `GET installer/measurements`, and the 200 of a stored PUT: the topics as stored, the state of
/// the MQTT client and the latest readings.
pub fn render_measurements(view: &MqttView<'_>, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let m = &view.settings.measurements;
    let doc = MeasurementsDoc {
        grid_power_topic: &m.grid_power_topic,
        grid_current_l1_topic: &m.grid_current_l1_topic,
        grid_current_l2_topic: &m.grid_current_l2_topic,
        grid_current_l3_topic: &m.grid_current_l3_topic,
        grid_voltage_topic: &m.grid_voltage_topic,
        grid_power_limit_topic: &m.grid_power_limit_topic,
        battery_power_topic: &m.battery_power_topic,
        solar_power_topic: &m.solar_power_topic,
        grid_overrun_topic: &m.overrun.topic,
        grid_overrun_delay_s: m.overrun.delay_s,
        use_retained: m.use_retained,
        http_inputs: http_input_names(meter_http_bits(m)),
        mqtt_state: view.session.state.as_str(),
        readings: readings_doc(view),
    };
    render::json(200, &doc, buf)
}

/// The answer of a measurements PUT, as [`render_put_mqtt`].
pub fn render_put_measurements(
    result: Result<(), ApiError>,
    view: &MqttView<'_>,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    match result {
        Ok(()) => render_measurements(view, buf),
        Err(e) => render::error(e, buf),
    }
}

/// `GET installer/vehicle`, and the 200 of a stored PUT: the topics as stored, the state of the MQTT
/// client, the latest readings and the topics that the broker refused.
pub fn render_vehicle(view: &VehicleResource<'_>, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let s = view.settings;
    // One snapshot, as in `readings_doc`.
    let readings = view.cells.snapshot().readings;
    let reading = |q: Quantity| reading_doc(readings[q.index()], view.now_ms);
    let connected = view.session.state == ConnectionState::Connected;
    let refused = |q: Quantity| connected && view.session.vehicle_refused & (1 << q.index()) != 0;
    let doc = VehicleDoc {
        soc_topic: &s.soc_topic,
        range_topic: &s.range_topic,
        range_unit: s.range_unit.as_str(),
        charge_time_left_topic: &s.charge_time_left_topic,
        charge_limit_topic: &s.charge_limit_topic,
        http_inputs: http_input_names(http_bits(s.http_inputs, Quantity::VehicleSoc)),
        mqtt_state: view.session.state.as_str(),
        readings: VehicleReadingsDoc {
            soc: reading(Quantity::VehicleSoc),
            range: reading(Quantity::VehicleRange),
            charge_time_left: reading(Quantity::VehicleChargeTimeLeft),
            charge_limit: reading(Quantity::VehicleChargeLimit),
        },
        // `topics()` is in `Quantity::VEHICLE` order.
        refused: s
            .topics()
            .into_iter()
            .zip(Quantity::VEHICLE)
            .filter(|(_, quantity)| refused(*quantity))
            .map(|((name, _), _)| name)
            .collect(),
    };
    render::json(200, &doc, buf)
}

/// The answer of a vehicle PUT, as [`render_put_mqtt`].
pub fn render_put_vehicle(
    result: Result<(), ApiError>,
    view: &VehicleResource<'_>,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    match result {
        Ok(()) => render_vehicle(view, buf),
        Err(e) => render::error(e, buf),
    }
}
