//! Readings sent over HTTP (`m3-http-inputs` D1, D4): `POST inputs/measurements` and `inputs/vehicle`,
//! with the input token. A report holds one or more values, each a number in the unit of the MQTT topic
//! of the same quantity, or `null` for one that the sender lost.
//!
//! After the body, [`InputReport::read`] hashes the token and reads the values, then [`accept`] does the
//! rest in one synchronous call under the lock of the config manager: what it checks still holds when it
//! stores the readings. All the values are stored at once with one receive time, or none is. It stores
//! readings and does nothing else: no command, no RAPI, no flash (`tests/mqtt_never_acts.rs`).

use core::fmt;

use config::ConfigManager;
use evse_core::measurement::{on_off_milli, Quantity, RangeUnit};
use serde::Serialize;

use crate::dto::{MeasurementsReport, VehicleReport};
use crate::error::ApiError;
use crate::input_token::{authorize, InputAuthorized, ShownToken};
use crate::installer::resetting;
use crate::json::Milli;
use crate::mqtt::dispatch::{http_bits, meter_http_bits, InputGroup, ReadingCells, Revisions};
use crate::queue::Slots;
use crate::render::{self, BufferFull, Reply};
use crate::route::parse;

/// What the paths of the reports, and no other, start with: the connection closes after the answer to
/// one, so that senders leave the connections of the commands free.
pub const PATHS: &[u8] = b"/api/v1/inputs/";

/// A report as it arrived.
pub struct InputReport<'a> {
    group: InputGroup,
    body: &'a [u8],
}

impl fmt::Debug for InputReport<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}, <withheld>", self.group)
    }
}

impl<'a> InputReport<'a> {
    pub(crate) fn new(group: InputGroup, body: &'a [u8]) -> Self {
        Self { group, body }
    }

    /// All the work that needs no settings: the hash of the token and the shape of the body. It refuses
    /// nothing, [`accept`] does, so that a bad body is told to the holder of the token only.
    pub fn read(&self, authorization: Option<&[u8]>) -> ReadReport {
        ReadReport {
            shown: ShownToken::new(authorization),
            body: match self.group {
                InputGroup::Measurements => ReadBody::Measurements(parse(self.body)),
                InputGroup::Vehicle => ReadBody::Vehicle(parse(self.body)),
            },
        }
    }
}

/// A report read before the lock of the config manager is taken, for [`accept`].
pub struct ReadReport {
    shown: ShownToken,
    body: ReadBody,
}

enum ReadBody {
    Measurements(Result<MeasurementsReport, ApiError>),
    Vehicle(Result<VehicleReport, ApiError>),
}

impl ReadBody {
    fn group(&self) -> InputGroup {
        match self {
            ReadBody::Measurements(_) => InputGroup::Measurements,
            ReadBody::Vehicle(_) => InputGroup::Vehicle,
        }
    }

    /// The values, all of them good: 400 for the shape of the body, then 422 for the first value, in the
    /// order of the quantities, that has another source or unit or is out of bounds.
    fn values(
        self,
        _token: &InputAuthorized<'_>,
        config: &ConfigManager,
    ) -> Result<Values, ApiError> {
        match self {
            ReadBody::Measurements(report) => {
                measurements(report?, meter_http_bits(&config.mqtt().measurements))
            }
            ReadBody::Vehicle(report) => {
                let vehicle = config.vehicle();
                let selected = http_bits(vehicle.http_inputs, Quantity::VehicleSoc);
                car(report?, selected, vehicle.range_unit)
            }
        }
    }
}

/// Stores a report, or refuses it and changes nothing: 401 without the token in force or on a unit that
/// is not claimed, 503 `busy` during a factory reset, 409 `inputs_changed` when settings that it depends
/// on were stored since `admitted`, which the caller took before the body, then 400 or 422. `now_ms`:
/// the monotonic time of the call.
pub fn accept(
    config: &ConfigManager,
    slots: &Slots,
    cells: &ReadingCells,
    report: ReadReport,
    admitted: Revisions,
    now_ms: u64,
) -> Result<(), ApiError> {
    let token = authorize(config, &report.shown)?;
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    let group = report.body.group();
    if !admitted.same_for(group, cells.revisions()) {
        return Err(ApiError::InputsChanged);
    }
    let Values { list, .. } = report.body.values(&token, config)?;
    if !cells.commit_report(&token, group, admitted, &list, now_ms) {
        return Err(ApiError::InputsChanged);
    }
    Ok(())
}

#[derive(Serialize)]
struct AcceptedDoc {
    accepted: bool,
}

/// The 200 of a report.
pub fn render_accepted(buf: &mut [u8]) -> Result<Reply, BufferFull> {
    render::json(200, &AcceptedDoc { accepted: true }, buf)
}

/// The good values of a report so far, in thousandths, `None` for a `null`.
struct Values {
    /// The inputs that come over HTTP, one bit per [`Quantity::index`].
    selected: u16,
    /// Room for every measurement, the most that one report holds.
    list: heapless::Vec<(Quantity, Option<i32>), { Quantity::COUNT - Quantity::VEHICLE.len() }>,
}

impl Values {
    fn new(selected: u16) -> Self {
        Self {
            selected,
            list: heapless::Vec::new(),
        }
    }

    /// Nothing for an absent member. `min` and `max` are in thousandths.
    fn add(
        &mut self,
        member: &'static str,
        quantity: Quantity,
        reported: Option<Option<Milli>>,
        min: i32,
        max: i32,
    ) -> Result<(), ApiError> {
        let Some(reported) = reported else {
            return Ok(());
        };
        if self.selected & (1 << quantity.index()) == 0 {
            return Err(refused(member));
        }
        let value = match reported {
            None => None,
            Some(Milli(Some(v))) if (min..=max).contains(&v) => Some(v),
            Some(_) => return Err(refused(member)),
        };
        // Never full: a quantity comes once at most.
        self.list
            .push((quantity, value))
            .map_err(|_| ApiError::InvalidBody)
    }

    fn not_empty(self) -> Result<Self, ApiError> {
        if self.list.is_empty() {
            return Err(ApiError::InvalidBody);
        }
        Ok(self)
    }
}

/// Without the bounds, which can be negative and the error envelope holds as unsigned.
fn refused(member: &'static str) -> ApiError {
    ApiError::InvalidField {
        field: member,
        min: None,
        max: None,
    }
}

const POWER: i32 = 500_000_000;
const CURRENT: i32 = 1_000_000;
const PERCENT: i32 = 100_000;

#[rustfmt::skip] // one value per line
fn measurements(r: MeasurementsReport, selected: u16) -> Result<Values, ApiError> {
    use Quantity::*;
    let mut values = Values::new(selected);
    values.add("grid_power_w", GridPower, r.grid_power_w, -POWER, POWER)?;
    values.add("grid_current_l1_a", GridCurrentL1, r.grid_current_l1_a, -CURRENT, CURRENT)?;
    values.add("grid_current_l2_a", GridCurrentL2, r.grid_current_l2_a, -CURRENT, CURRENT)?;
    values.add("grid_current_l3_a", GridCurrentL3, r.grid_current_l3_a, -CURRENT, CURRENT)?;
    values.add("grid_voltage_v", GridVoltage, r.grid_voltage_v, 80_000, 480_000)?;
    values.add("grid_power_limit_w", GridPowerLimit, r.grid_power_limit_w, 0, POWER)?;
    values.add("battery_power_w", BatteryPower, r.battery_power_w, -POWER, POWER)?;
    values.add("solar_power_w", SolarPower, r.solar_power_w, -POWER, POWER)?;
    let signal = r.grid_overrun.map(|v| v.map(|on| Milli(Some(on_off_milli(on)))));
    values.add("grid_overrun", GridOverrun, signal, 0, on_off_milli(true))?;
    values.not_empty()
}

#[rustfmt::skip] // one value per line
fn car(r: VehicleReport, selected: u16, unit: RangeUnit) -> Result<Values, ApiError> {
    use Quantity::*;
    if r.range_km.is_some() && r.range_mi.is_some() {
        return Err(ApiError::InvalidBody);
    }
    let mut values = Values::new(selected);
    values.add("soc_pct", VehicleSoc, r.soc_pct, 0, PERCENT)?;
    for (member, reported, of) in [
        ("range_km", r.range_km, RangeUnit::Km),
        ("range_mi", r.range_mi, RangeUnit::Mi),
    ] {
        if reported.is_some() && of != unit {
            return Err(refused(member)); // Nova converts none
        }
        values.add(member, VehicleRange, reported, 0, 2_000_000)?;
    }
    values.add("charge_time_left_s", VehicleChargeTimeLeft, r.charge_time_left_s, 0, 604_800_000)?;
    values.add("charge_limit_pct", VehicleChargeLimit, r.charge_limit_pct, 0, PERCENT)?;
    values.not_empty()
}

#[cfg(test)]
mod tests;
