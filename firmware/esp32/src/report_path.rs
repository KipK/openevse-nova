//! `POST /api/v1/inputs/measurements` and `inputs/vehicle` (change `m3-http-inputs`, D4): the readings
//! that a sender gives over HTTP, stored for the control loop beside those of MQTT.
//!
//! Synchronous. The hash of the token and the parse of the body come first, for the lock of the config
//! manager is a critical section; the checks and the commit are under it. So a store of the settings or
//! of the token, and a factory reset, come before the report or after it, never between its checks and
//! its readings. A client that goes away changes nothing. It waits for neither the flash nor core 1,
//! which takes the readings on its next turn.

use api::error::ApiError;
use api::input_report::{self, InputReport};
use api::mqtt::dispatch::Revisions;
use api::render::Reply;
use embassy_time::Instant;

use crate::config_task::read_config;
use crate::shared::{MQTT_READINGS, SLOTS};

/// `admitted`: taken before the body of the request.
#[inline(never)]
pub fn accept(
    report: InputReport<'_>,
    authorization: Option<&[u8]>,
    admitted: Revisions,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    // Rendered first: nothing can fail once the readings are stored.
    let reply = input_report::render_accepted(buf).map_err(|_| ApiError::Busy)?;
    let report = report.read(authorization);
    let cells = &MQTT_READINGS;
    read_config(|c| {
        let now_ms = Instant::now().as_millis();
        input_report::accept(c, &SLOTS, cells, report, admitted, now_ms)
    })
    .unwrap_or(Err(ApiError::Busy))?;
    Ok(reply)
}
