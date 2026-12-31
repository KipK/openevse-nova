//! Status and JSON body of a response (design D2, D4), written into a caller-owned buffer so
//! the crate needs no allocator. Domain types are converted to wire types here and in
//! [`crate::state`]; they stay serde-free.

use core::fmt::{self, Write};

use evse_core::constraints::Gate;
use evse_core::measurement::RangeUnit;
use heapless::{String, Vec};
use rapi::ConsoleHint;
use serde::Serialize;

use crate::console::Refusal;
use crate::error::ApiError;

/// The buffer was too small for the document. Every document has a fixed worst case that a
/// test keeps under its buffer, so this signals a sizing bug, not an input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BufferFull;

/// A rendered response: the body is `buf[..len]` of the buffer it was rendered into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub len: usize,
    /// Value of the `Retry-After` header (429 only).
    pub retry_after_s: Option<u32>,
}

/// Number of permission gates; the capacity of every gate list.
pub const GATE_COUNT: usize = Gate::ALL.len();

/// Buffer sizes of the documents (design D2). The state document's worst case (every warning,
/// every shedding input, every field at the width of its type) is the figure the worst-case test
/// asserts, 2,613 B; 2,688 B since `m2-load-shedding` (2,048 B before, its D10).
/// 2,880 B since `m2-solar-divert` (D11): the widest measurements document, with eight topics, is
/// 2,811 B, and the widest state document, with the `solar` object, 2,838 B.
/// 2,944 B since `m2-session-limits`: 2,932 B with `session_limit` and its gate.
/// 3,120 B since `m2-schedule-boost` (D11): `boost`, `schedule` and the gate `schedule`.
/// 3,264 B since `m3-vehicle-data` (D6): 3,258 B with `vehicle`.
/// 3,344 B since `m3-controller-health` (D3): 3,328 B with `limits.temperature_ma` and the warnings
/// `temperature_limited` and `safety_check_disabled`.
/// 3,380 B since `m4-rfid` (D6): `rfid` and `remote_start`.
/// 3,408 B since `m3-disable-while-paused` (D8): 3,407 B with `vehicle_wake`.
/// 3,436 B since `m5-round-figures` (D5): 3,434 B with `limits.cable_at_least_ma`.
/// The widest measurements document is 3,251 B since `m5-overrun-signal`, under it.
pub const STATE_BUF: usize = 3436;
/// Enough for every error envelope (a test renders them all into it); 208 B before the ninth gate.
pub const ERROR_BUF: usize = 224;

pub fn json<T: Serialize>(status: u16, value: &T, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let len = crate::json::to_slice(value, buf)?;
    Ok(Reply {
        status,
        len,
        retry_after_s: None,
    })
}

/// Wire name of a gate, as in the contract's `Gate` enum.
pub fn gate_name(gate: Gate) -> &'static str {
    names!(gate, Gate {
        ModeOff => "mode_off",
        ControllerFault => "controller_fault",
        HeartbeatUnavailable => "heartbeat_unavailable",
        UnsupportedController => "unsupported_controller",
        InstallerConfigInvalid => "installer_config_invalid",
        BelowMinimum => "below_minimum",
        FirmwareUpdate => "firmware_update",
        SessionLimit => "session_limit",
        Schedule => "schedule",
        Rfid => "rfid",
        ManualStart => "manual_start",
    })
}

#[derive(Serialize)]
struct Envelope {
    error: Detail,
}

/// `code` plus the parameters of the variant; the rest are absent from the JSON.
#[derive(Serialize)]
struct Detail {
    code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    field: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    allowed: Option<&'static [u64]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_ma: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_ma: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_s: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_s: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_wh: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_wh: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_pct: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_pct: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_km: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_km: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_mi: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_mi: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after_s: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gates: Option<Vec<&'static str, GATE_COUNT>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_bytes: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<heapless::String<40>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    over_bytes: Option<u16>,
}

impl Detail {
    fn new(code: &'static str) -> Self {
        Detail {
            code,
            field: None,
            min: None,
            max: None,
            allowed: None,
            min_ma: None,
            max_ma: None,
            min_s: None,
            max_s: None,
            min_wh: None,
            max_wh: None,
            min_pct: None,
            max_pct: None,
            min_km: None,
            max_km: None,
            min_mi: None,
            max_mi: None,
            retry_after_s: None,
            gates: None,
            max_bytes: None,
            reason: None,
            hint: None,
            over_bytes: None,
        }
    }
}

fn detail(e: ApiError) -> Detail {
    let mut d = Detail::new(e.code());
    match e {
        ApiError::InvalidField { field, min, max } => {
            d.field = Some(field);
            d.min = min;
            d.max = max;
        }
        ApiError::TextsTooLong { over_bytes } => d.over_bytes = Some(over_bytes),
        ApiError::InvalidPhases => {
            d.field = Some("phases");
            d.allowed = Some(&config::INSTALLER_PHASES);
        }
        ApiError::LimitOutOfRange { min_ma, max_ma } => {
            d.min_ma = Some(min_ma);
            d.max_ma = Some(max_ma);
        }
        ApiError::DurationOutOfRange { min_s, max_s } => {
            d.min_s = Some(min_s);
            d.max_s = Some(max_s);
        }
        ApiError::EnergyOutOfRange { min_wh, max_wh } => {
            d.min_wh = Some(min_wh);
            d.max_wh = Some(max_wh);
        }
        ApiError::SocOutOfRange { min_pct, max_pct } => {
            d.min_pct = Some(min_pct);
            d.max_pct = Some(max_pct);
        }
        ApiError::RangeOutOfRange { unit, min, max } => match unit {
            RangeUnit::Km => {
                d.min_km = Some(min);
                d.max_km = Some(max);
            }
            RangeUnit::Mi => {
                d.min_mi = Some(min);
                d.max_mi = Some(max);
            }
        },
        ApiError::LockedOut { retry_after_s } | ApiError::TooSoon { retry_after_s } => {
            d.retry_after_s = Some(retry_after_s);
        }
        ApiError::ImageTooLarge { max_bytes } => d.max_bytes = Some(max_bytes),
        ApiError::InvalidImage { reason } => d.reason = Some(reason),
        ApiError::DownloadFailed { reason } => d.reason = Some(reason.reason()),
        ApiError::CommandRefused(r) => {
            d.reason = Some(r.reason());
            match r {
                Refusal::TooSoon { retry_after_s } => d.retry_after_s = Some(retry_after_s),
                Refusal::Forbidden(hint) => d.hint = hint.map(ConsoleHint::text),
                _ => {}
            }
        }
        ApiError::GateClosed(gates) => {
            let mut names = Vec::new();
            for gate in gates.iter() {
                // Cannot fail: the vector holds every gate.
                let _ = names.push(gate_name(gate));
            }
            d.gates = Some(names);
        }
        _ => {}
    }
    d
}

/// The D4 error envelope `{"error": {"code": …}}` with the status of `e`.
pub fn error(e: ApiError, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let envelope = Envelope { error: detail(e) };
    let mut reply = json(e.status(), &envelope, buf)?;
    reply.retry_after_s = e.retry_after_s();
    Ok(reply)
}

/// The members of the HTTP `error` object of `e` as a refusal over MQTT gives them
/// ([`crate::mqtt::command::Refusal`]), from the value of its first one, `code`, to the closing
/// brace. Taken from the HTTP answer itself, so that the two cannot differ.
pub(crate) fn write_reason(e: ApiError, w: &mut dyn Write) -> fmt::Result {
    let mut buf = [0; ERROR_BUF];
    let len = error(e, &mut buf).map_err(|BufferFull| fmt::Error)?.len;
    let members = buf
        .get(..len)
        .and_then(|json| core::str::from_utf8(json).ok())
        .and_then(|json| {
            json.strip_prefix("{\"error\":{\"code\":")?
                .strip_suffix('}')
        })
        .ok_or(fmt::Error)?;
    w.write_str(members)
}

/// `{}`: the 200 of logout and PIN, the 202 of restart and factory reset.
#[derive(Serialize)]
pub struct EmptyDoc {}

/// `{"restart_required": true}`: the 200 of a system PUT.
#[derive(Serialize)]
pub struct RestartRequired {
    pub restart_required: bool,
}

/// 200 of a login.
#[derive(Serialize)]
pub struct LoginResult<'a> {
    pub token: &'a str,
    pub idle_timeout_s: u32,
    pub expires_in_s: u32,
}

/// Body of `GET` and `PUT /installer/limits`.
#[derive(Serialize)]
pub struct InstallerLimitsDoc {
    pub max_current_ma: Option<u32>,
    pub phases: u8,
    pub phases_defaulted: bool,
    pub saved: bool,
    pub apply_pending: bool,
}

/// Body of `GET` and `PUT /installer/shedding`; a limit that is not set is null.
#[derive(Serialize)]
pub struct InstallerSheddingDoc {
    pub enabled: bool,
    pub power_limit_w: Option<u32>,
    pub current_limit_ma: Option<u32>,
    pub refresh_delay_s: u16,
    pub fallback: &'static str,
    pub rise_filter_s: u16,
}

/// Body of `GET` and `PUT /installer/solar`; the refresh delay is the shedding one.
#[derive(Serialize)]
pub struct InstallerSolarDoc {
    pub enabled: bool,
    pub reference: &'static str,
    pub accepted_grid_power_w: u32,
    pub hold_s: u16,
    pub battery: &'static str,
    pub refresh_delay_s: u16,
}

/// Body of `GET /installer/system`; secrets are reported only as set or not.
#[derive(Serialize)]
pub struct InstallerSystemDoc<'a> {
    pub hostname: &'a str,
    pub wifi_ssid: &'a str,
    pub wifi_psk_set: bool,
    pub sntp_server: &'a str,
}

/// Body of `GET /installer/voltage`.
#[derive(Serialize)]
pub struct InstallerVoltageDoc {
    pub nominal_voltage_mv: u32,
}

/// Body of `GET` and of a stored `PUT /installer/led`.
#[derive(Serialize)]
pub struct InstallerLedDoc {
    pub brightness_pct: u8,
    pub rest_brightness_pct: u8,
    pub rest_delay_s: u16,
}

/// Body of `GET` and of a stored `PUT /installer/wake`.
#[derive(Serialize)]
pub struct InstallerWakeDoc {
    pub wake_vehicle: bool,
    pub short_charge: bool,
    pub manual_start: bool,
}

/// Body of `GET` and of a stored `PUT /installer/display-text`.
#[derive(Serialize)]
pub struct InstallerDisplayTextDoc {
    pub display_text: &'static str,
    pub off_at_rest: bool,
}

/// Body of `GET /installer/host-names`.
#[derive(Serialize)]
pub struct InstallerHostNamesDoc<'a> {
    pub extra_host_names: &'a [String<64>],
}
