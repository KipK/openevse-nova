//! `POST /api/v1/installer/wifi-join` (`m1-setup-network` D5): the access check, the body check
//! and the pure reply builders. The radio side (admission, the numbered mailbox, the sequence)
//! lives in the `wifi` task; nothing here waits for it or touches it.
//!
//! The password is held as a [`Secret`] from the body to the mailbox and appears in no reply.
//! Copies, each wiped on drop: the body's `dto::SecretText` buffer (one copy while parsing,
//! dropped at the end of `parse_wifi_join`, wiped also when its decoding fails), then the
//! `Secret` that moves through `WifiJoin`, `JoinRequest` and the mailbox with no clone. Not
//! wiped: the HTTP request buffer the body was read into, and stack copies left by moves (the
//! I13 gap record in the design).

use config::Secret;
use heapless::String;

use crate::auth::Authorized;
use crate::error::ApiError;
use crate::installer_auth::InstallerAuth;
use crate::render::{self, BufferFull, Reply};
use crate::route::{Gated, WifiJoin};
use crate::ws::Interface;

/// A join request that passed access control and the body rules: the glue hands it to the `wifi`
/// task. It carries the interface so that the task waits 1 s before it cuts the station link
/// of a join made through the station (D5 step 1). It does not say the radio is free: 503 `busy`
/// is the task's answer, or the handler's after its 2 s wait.
#[derive(Debug)]
#[must_use = "an admitted join request is handed to the wifi task and answered"]
pub struct JoinRequest {
    pub interface: Interface,
    pub ssid: String<32>,
    /// `None`: the stored password, which the `wifi` task fills in at the take, only when its own
    /// credentials are those of `ssid` (I17).
    pub psk: Option<Secret<63>>,
}

impl JoinRequest {
    /// The join came through the station.
    pub fn via_station(&self) -> bool {
        self.interface == Interface::Station
    }
}

/// Precedence of every installer route: PIN state 409, session 401, lockout 429, then the body
/// (400, then 422), and only then the stored-password rule. Without a session no join starts.
///
/// An absent `wifi_psk` is accepted only for the stored SSID (`stored_ssid`): for any other one
/// the stored password is never offered, 422 `invalid_field` `wifi_psk` (Review 0.8 R3). This is
/// the early answer; the `wifi` task checks again at the take, where the password is used
/// (safety review 0.9 S2, I17).
pub fn admit(
    auth: &mut InstallerAuth,
    call: Gated<'_, WifiJoin, Authorized>,
    authorization: Option<&[u8]>,
    now_ms: u64,
    interface: Interface,
    stored_ssid: &str,
) -> Result<JoinRequest, ApiError> {
    let authorized = auth.authorize(authorization, now_ms)?;
    let WifiJoin { ssid, psk } = call.open(&authorized)?;
    if psk.is_none() && ssid.as_str() != stored_ssid {
        return Err(ApiError::InvalidField {
            field: "wifi_psk",
            min: None,
            max: None,
        });
    }
    Ok(JoinRequest {
        interface,
        ssid,
        psk,
    })
}

/// 202 `{"join": n}`, or the refusal (503 `busy`, 422 `wifi_psk` from the take).
pub fn render_reply(result: Result<u32, ApiError>, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    #[derive(serde::Serialize)]
    struct Accepted {
        join: u32,
    }
    match result {
        Ok(join) => render::json(202, &Accepted { join }, buf),
        Err(e) => render::error(e, buf),
    }
}
