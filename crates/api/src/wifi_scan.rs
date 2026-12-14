//! `POST /api/v1/installer/wifi-scan` (`m1-web-ui` A8, design D10): the access check and the
//! pure reply builder. The radio side (the scan gate, the 5 s bound, the cool-downs) lives in the
//! `wifi` task; nothing here waits for it or touches it.
//!
//! The SSIDs come from the air, so they are hostile input: [`build_reply`] is total over any
//! bytes and drops what the UI must not render.

use heapless::Vec;
use serde::Serialize;

use crate::auth::Authorized;
use crate::error::ApiError;
use crate::installer_auth::InstallerAuth;
use crate::render::{BufferFull, Reply};
use crate::route::Gated;

/// Bounds of `rssi_dbm` in `api/openapi.yaml` (`WifiNetwork`, `StationInfo`).
pub const RSSI_MIN_DBM: i8 = -127;
/// See [`RSSI_MIN_DBM`].
pub const RSSI_MAX_DBM: i8 = 0;

/// The reply lists at most this many networks.
pub const MAX_NETWORKS: usize = 12;
/// An SSID is at most 32 bytes (IEEE 802.11); a longer one is not a valid record.
pub const SSID_MAX_BYTES: usize = 32;
/// Buffer for the reply. Worst case: 12 entries whose 32-byte SSIDs are all `"` or `\` (64 bytes
/// escaped) is 1,274 B, so no `\u` escape is ever needed either (control characters are dropped).
pub const SCAN_BUF: usize = 1600;

/// Proof that a scan request passed access control and its body check: the glue may ask the
/// `wifi` task for a scan. It does not say the radio is free (503 `busy` is the task's answer).
#[derive(Debug)]
#[must_use = "an admitted scan request is answered"]
pub struct ScanRequest(());

/// Access control for the scan route: PIN state 409, session 401, lockout 429, then the body
/// (400). Without a session no scan starts.
pub fn admit(
    auth: &mut InstallerAuth,
    call: Gated<'_, (), Authorized>,
    authorization: Option<&[u8]>,
    now_ms: u64,
) -> Result<ScanRequest, ApiError> {
    let authorized = auth.authorize(authorization, now_ms)?;
    call.open(&authorized)?;
    Ok(ScanRequest(()))
}

/// One record of the radio's scan result, as the driver reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanRecord<'a> {
    pub ssid: &'a [u8],
    pub rssi_dbm: i8,
    pub open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Network<'a> {
    pub ssid: &'a str,
    pub rssi_dbm: i8,
    pub open: bool,
}

/// `WifiScanReply` of the contract.
#[derive(Debug, Serialize)]
pub struct ScanReply<'a> {
    pub networks: Vec<Network<'a>, MAX_NETWORKS>,
}

/// The format characters (Unicode category Cf) that change how text is laid out or hide in it:
/// zero-width and directional marks, the bidi embeddings, overrides and isolates (a hostile SSID
/// could reorder the text around it), the word joiner and invisible operators, the BOM. The list
/// is explicit so that no Unicode table is needed.
fn is_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
    )
}

/// An SSID the reply may show: 1 to 32 bytes of UTF-8 without a control or a format (bidi,
/// zero-width) character. An empty SSID is a hidden network.
fn visible_ssid(raw: &[u8]) -> Option<&str> {
    if raw.is_empty() || raw.len() > SSID_MAX_BYTES {
        return None;
    }
    let ssid = core::str::from_utf8(raw).ok()?;
    (!ssid.chars().any(|c| c.is_control() || is_format_char(c))).then_some(ssid)
}

/// Strongest first; equal signals by SSID, so the order never depends on the radio's.
fn rank<'n>(n: &'n Network<'_>) -> (core::cmp::Reverse<i8>, &'n str) {
    (core::cmp::Reverse(n.rssi_dbm), n.ssid)
}

/// The visible networks, one per SSID (the strongest), strongest first, at most [`MAX_NETWORKS`]:
/// what the `wifi` task keeps once, when it stores a scan result. Total: any number of records of
/// any bytes. The list is kept sorted as it grows (an insertion at the first weaker entry, the
/// weakest dropped when it is full), so no sort is needed and the working set is the 12 entries.
pub fn select<'a>(
    records: impl IntoIterator<Item = ScanRecord<'a>>,
) -> Vec<Network<'a>, MAX_NETWORKS> {
    let mut networks: Vec<Network<'a>, MAX_NETWORKS> = Vec::new();
    for record in records {
        let Some(ssid) = visible_ssid(record.ssid) else {
            continue;
        };
        let candidate = Network {
            ssid,
            // The contract says -127..=0 (`WifiNetwork.rssi_dbm`); the driver may report more.
            rssi_dbm: record.rssi_dbm.clamp(RSSI_MIN_DBM, RSSI_MAX_DBM),
            open: record.open,
        };
        if let Some(known) = networks.iter().position(|n| n.ssid == ssid) {
            if candidate.rssi_dbm <= networks[known].rssi_dbm {
                continue;
            }
            // The stronger entry takes the old one's place in the ranking.
            networks.remove(known);
        }
        let at = networks
            .iter()
            .position(|n| rank(&candidate) < rank(n))
            .unwrap_or(networks.len());
        if networks.is_full() {
            if at == networks.len() {
                // Weaker than all twelve kept.
                continue;
            }
            networks.pop();
        }
        // Cannot fail: not full here, and `at <= len`.
        let _ = networks.insert(at, candidate);
    }
    networks
}

/// [`select`] over a slice, as the contract's `WifiScanReply` value.
pub fn build_reply<'a>(records: &[ScanRecord<'a>]) -> ScanReply<'a> {
    ScanReply {
        networks: select(records.iter().copied()),
    }
}

/// Write `WifiScanReply` straight into `buf` (200): the same bytes `render::json` writes for
/// [`build_reply`] (a test compares them), without a `serde_json_core` instantiation for it. The
/// SSIDs are already visible text (no control character), so only `"` and `\` need an escape.
pub fn render_reply<'a>(
    networks: impl IntoIterator<Item = Network<'a>>,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    let mut out = Cursor { buf, len: 0 };
    out.put(br#"{"networks":["#)?;
    for (i, network) in networks.into_iter().take(MAX_NETWORKS).enumerate() {
        if i > 0 {
            out.put(b",")?;
        }
        out.put(br#"{"ssid":""#)?;
        for &byte in network.ssid.as_bytes() {
            if byte == b'"' || byte == b'\\' {
                out.put(b"\\")?;
            }
            out.put(&[byte])?;
        }
        out.put(br#"","rssi_dbm":"#)?;
        let dbm = network.rssi_dbm;
        if dbm < 0 {
            out.put(b"-")?;
        }
        let magnitude = dbm.unsigned_abs();
        if magnitude >= 100 {
            out.put(&[b'0' + magnitude / 100])?;
        }
        if magnitude >= 10 {
            out.put(&[b'0' + magnitude / 10 % 10])?;
        }
        out.put(&[b'0' + magnitude % 10])?;
        out.put(if network.open {
            br#","open":true}"#.as_slice()
        } else {
            br#","open":false}"#.as_slice()
        })?;
    }
    out.put(b"]}")?;
    Ok(Reply {
        status: 200,
        len: out.len,
        retry_after_s: None,
    })
}

struct Cursor<'b> {
    buf: &'b mut [u8],
    len: usize,
}

impl Cursor<'_> {
    fn put(&mut self, bytes: &[u8]) -> Result<(), BufferFull> {
        let end = self.len.checked_add(bytes.len()).ok_or(BufferFull)?;
        self.buf
            .get_mut(self.len..end)
            .ok_or(BufferFull)?
            .copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }
}
