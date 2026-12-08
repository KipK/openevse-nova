//! Strict request DTOs (design D2, D5). Every struct denies unknown fields, matching
//! `additionalProperties: false` in `api/openapi.yaml`. String fields use fixed buffers sized to
//! the contract `maxLength`, so an over-long string is a deserialisation error (400).

use heapless::String;
use serde::{de::Error as _, Deserialize, Deserializer};

/// `{}`: the body of the commands and routes that carry no data.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Empty {}

/// Persistent mode. TODO(3.1): map to the `evse-core` mode type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Normal,
    Off,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModeCommand {
    pub mode: Mode,
}

/// Range checks belong to the charger (422 `limit_out_of_range`, task 3.1); only the JSON type
/// (u32) is checked here.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermanentLimitCommand {
    pub limit_ma: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemporaryLimitCommand {
    pub limit_ma: u32,
    pub duration_s: u32,
}

/// Deserialises a JSON string into a fixed buffer, decoding escapes. `serde-json-core` hands
/// escapes through verbatim, which would silently alter a PIN or password containing `"` or `\`.
/// A result that does not fit the buffer, or an invalid escape, is an error (400).
fn text<'de, D: Deserializer<'de>, const N: usize>(d: D) -> Result<String<N>, D::Error> {
    let raw = <&str>::deserialize(d)?;
    let mut out = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        let decoded = if c == '\\' {
            match chars.next() {
                Some(e @ ('"' | '\\' | '/')) => e,
                Some('b') => '\u{8}',
                Some('f') => '\u{c}',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some('u') => {
                    let mut code = 0u32;
                    for _ in 0..4 {
                        let digit = chars.next().and_then(|h| h.to_digit(16));
                        code = code * 16 + digit.ok_or_else(|| D::Error::custom("bad escape"))?;
                    }
                    // Surrogate halves are not scalar values: refused.
                    char::from_u32(code).ok_or_else(|| D::Error::custom("bad escape"))?
                }
                _ => return Err(D::Error::custom("bad escape")),
            }
        } else {
            c
        };
        out.push(decoded)
            .map_err(|()| D::Error::custom("string too long"))?;
    }
    Ok(out)
}

fn some_text<'de, D: Deserializer<'de>, const N: usize>(
    d: D,
) -> Result<Option<String<N>>, D::Error> {
    text::<D, N>(d).map(Some)
}

pub type Pin = String<32>;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    #[serde(deserialize_with = "text::<_, 32>")]
    pub pin: Pin,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinRequest {
    #[serde(deserialize_with = "text::<_, 32>")]
    pub new_pin: Pin,
    #[serde(default, deserialize_with = "some_text::<_, 32>")]
    pub current_pin: Option<Pin>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerLimitsUpdate {
    pub max_current_ma: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerSystemUpdate {
    pub nominal_voltage_mv: u32,
    #[serde(deserialize_with = "text::<_, 32>")]
    pub hostname: String<32>,
    #[serde(deserialize_with = "text::<_, 32>")]
    pub wifi_ssid: String<32>,
    /// Absent keeps the stored password, `""` clears it, otherwise sets it.
    #[serde(default, deserialize_with = "some_text::<_, 63>")]
    pub wifi_psk: Option<String<63>>,
    #[serde(deserialize_with = "text::<_, 64>")]
    pub sntp_server: String<64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryResetRequest {
    /// Must equal `"factory-reset"`; anything else is an unconfirmed reset (400).
    #[serde(deserialize_with = "text::<_, 16>")]
    pub confirm: String<16>,
    #[serde(deserialize_with = "text::<_, 32>")]
    pub current_pin: Pin,
}
