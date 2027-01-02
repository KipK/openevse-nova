//! The language packs of the page (change `m6-language-packs`, design D3, D4): the routes under
//! [`PREFIX`], who is refused and in what order, the bound per hour, and when a download ends.
//! Pure: the glue fetches, writes and serves.
//!
//! **Order of refusals** of `PUT`, the first that applies: 403 (Host, Origin); 404 (no such
//! language); 405; 413, 400 (a body); then [`admit_add`]: 503 `busy` while the packs are not read,
//! 409 `languages_full`, `clock_not_set`,
//! `image_not_confirmed`, `charge_in_progress` (MQTT enabled), `update_in_progress`; 503 `busy`
//! (another language, a factory reset, a restart, the access point up, memory), `storage_error`;
//! 409 `too_soon`. Only an admitted request counts for the hour.
//!
//! **Glue obligations** (firmware group):
//! - call [`parse`] for a path that [`is_language`] before `route::dispatch`, which knows none of
//!   them;
//! - `GET`: [`packs_read`];
//! - `PUT`: [`admit_add`], then the name, [`LanguageJob::start`] for MQTT's token,
//!   [`Memory::after_cut`], the connection, [`PackRange`](crate::firmware_update::site::PackRange)
//!   for each range, [`accept_pack`] before the first flash call;
//! - [`Download::check`] before each range and each flash call, and every 250 ms, **until the
//!   addition is committed** (`nvs_map::Addition::committed`): then the calls go to their end, and
//!   the answer is 200 once the pack is listed;
//! - keep the [`LanguageJob`] until the last flash call has ended, and release it before the answer
//!   is written;
//! - the job does not end with the client: a download goes on without it.

use evse_core::language::{PackCode, PACK_MAX_BYTES};
use heapless::String;

use crate::error::ApiError;
use crate::firmware_update::site::DownloadFailure;
use crate::firmware_update::{charge_check, ChargerView};
use crate::guard::{self, HostPolicy};
use crate::queue::{LanguageJob, Slots};
use crate::route::Request;

pub const PREFIX: &[u8] = b"/api/v1/languages/";
/// A pack is served as it is stored, with these and `ui::CACHE_CONTROL`.
pub const CONTENT_TYPE: &str = "application/json";
pub const CONTENT_ENCODING: &str = "gzip";
/// At most this many additions are admitted in one hour.
pub const ADDITIONS_PER_HOUR: usize = 10;
const HOUR_MS: u64 = 3_600_000;
/// From MQTT's token to the end of a download, a flash call under way aside.
pub const DOWNLOAD_MAX_MS: u64 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// `GET`: the pack, or 404 when the language is not kept.
    Read(PackCode),
    /// `PUT`: 200 once it is stored.
    Add(PackCode),
    /// `DELETE`: 204, also when it was not kept.
    Remove(PackCode),
}

/// Whether the request is for [`parse`] and not for the router.
pub fn is_language(path: &[u8]) -> bool {
    path.starts_with(PREFIX)
}

/// `PUT` and `DELETE` carry no body, and their `Content-Type` is not looked at: a page of another
/// origin cannot send them without a preflight, and the Origin rule refuses it here.
pub fn parse(policy: &HostPolicy, req: &Request<'_>) -> Result<Asked, ApiError> {
    guard::check_host_origin(policy, req.host, req.origin)?;
    let path = req.path.split(|&b| b == b'?').next().unwrap_or_default();
    let code = path
        .strip_prefix(PREFIX)
        .and_then(PackCode::parse)
        .ok_or(ApiError::NotFound)?;
    let asked = match req.method {
        b"GET" => return Ok(Asked::Read(code)),
        b"PUT" => Asked::Add(code),
        b"DELETE" => Asked::Remove(code),
        _ => return Err(ApiError::MethodNotAllowed),
    };
    guard::check_body_len(req.body.len())?;
    if !req.body.is_empty() {
        return Err(ApiError::InvalidBody);
    }
    Ok(asked)
}

/// The additions of the last hour, all clients together.
#[derive(Clone, Copy, Debug)]
pub struct HourLimit {
    /// When each of the last ones was admitted; the oldest is at `next` once all are taken.
    at_ms: [u64; ADDITIONS_PER_HOUR],
    next: u8,
    taken: u8,
}

impl HourLimit {
    pub const fn new() -> Self {
        Self {
            at_ms: [0; ADDITIONS_PER_HOUR],
            next: 0,
            taken: 0,
        }
    }

    /// Counts one at `now_ms`, a monotonic time, or 409 `too_soon` with the time left.
    fn admit(&mut self, now_ms: u64) -> Result<(), ApiError> {
        let next = usize::from(self.next) % ADDITIONS_PER_HOUR;
        if usize::from(self.taken) == ADDITIONS_PER_HOUR {
            let free_at_ms = self.at_ms[next].saturating_add(HOUR_MS);
            if now_ms < free_at_ms {
                let left_s = (free_at_ms - now_ms).div_ceil(1000);
                return Err(ApiError::TooSoon {
                    retry_after_s: u32::try_from(left_s).unwrap_or(u32::MAX),
                });
            }
        } else {
            self.taken += 1;
        }
        self.at_ms[next] = now_ms;
        self.next = ((next + 1) % ADDITIONS_PER_HOUR) as u8;
        Ok(())
    }
}

impl Default for HourLimit {
    fn default() -> Self {
        Self::new()
    }
}

/// The heap figures of a download, measured by the glue (design D4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    /// Free now, and what MQTT gives back when it leaves.
    pub free_with_mqtt_bytes: u32,
    /// The connection, the sector and the request.
    pub need_bytes: u32,
    /// What must stay free for an Off to be stored at its usual speed (`HEAP_RESERVE_BYTES`).
    pub reserve_bytes: u32,
}

impl Memory {
    pub fn allows(&self) -> bool {
        self.covers(self.free_with_mqtt_bytes)
    }

    /// Once MQTT has left, before the connection is allocated, with what is free then. 502
    /// `download_failed`, reason `memory`, and also for an allocation that fails: never `busy`,
    /// which the page would ask again, ending MQTT each time. The request stays counted.
    pub fn after_cut(&self, free_bytes: u32) -> Result<(), ApiError> {
        if self.covers(free_bytes) {
            Ok(())
        } else {
            Err(DownloadFailure::Memory.into())
        }
    }

    fn covers(&self, free_bytes: u32) -> bool {
        u64::from(free_bytes) >= u64::from(self.need_bytes) + u64::from(self.reserve_bytes)
    }
}

/// The unit as it is when a language is asked for.
pub struct Unit<'a, 'v> {
    /// The languages kept: `None` until the start has read them ([`packs_read`]). A unit without a
    /// pack area has read them: none.
    pub kept: Option<&'v [PackCode]>,
    /// How many languages the data partition has room for; 0 when it can hold none.
    pub capacity: usize,
    pub clock_set: bool,
    /// The running image is confirmed.
    pub confirmed: bool,
    /// MQTT is enabled in the settings.
    pub mqtt_enabled: bool,
    pub charger: Option<ChargerView<'v>>,
    pub slots: &'a Slots,
    pub access_point: bool,
    pub memory: Memory,
}

/// 409 `charge_in_progress` while a charge runs and MQTT is enabled: a signal or an order sent
/// while it is away would be lost. Without MQTT nothing can be.
pub fn charge_refusal(mqtt_enabled: bool, view: Option<&ChargerView<'_>>) -> Result<(), ApiError> {
    if mqtt_enabled {
        charge_check(view)
    } else {
        Ok(())
    }
}

/// Admission of an addition, in one step: nothing here waits. `now_ms` is monotonic.
pub fn admit_add<'a>(
    code: PackCode,
    unit: &Unit<'a, '_>,
    limit: &mut HourLimit,
    now_ms: u64,
) -> Result<LanguageJob<'a>, ApiError> {
    let kept = packs_read(unit.kept)?;
    let full = kept.len() >= unit.capacity && !kept.contains(&code);
    if full && unit.capacity > 0 {
        return Err(ApiError::LanguagesFull);
    }
    if !unit.clock_set {
        return Err(ApiError::ClockNotSet);
    }
    if !unit.confirmed {
        return Err(ApiError::ImageNotConfirmed);
    }
    charge_refusal(unit.mqtt_enabled, unit.charger.as_ref())?;
    let job = unit.slots.begin_language()?;
    if unit.access_point || !unit.memory.allows() {
        return Err(ApiError::Busy);
    }
    if unit.capacity == 0 {
        return Err(ApiError::StorageError);
    }
    limit.admit(now_ms)?;
    Ok(job)
}

/// Admission of a removal: no bound, no network, MQTT stays.
pub fn admit_remove<'a>(
    slots: &'a Slots,
    kept: Option<&[PackCode]>,
    storage: bool,
) -> Result<LanguageJob<'a>, ApiError> {
    packs_read(kept)?;
    let job = slots.begin_language()?;
    if !storage {
        return Err(ApiError::StorageError);
    }
    Ok(job)
}

/// What the routes need of the packs, which the start reads while the charger runs: until then they
/// are not known, which is not "none". `GET`, `PUT` and `DELETE` answer 503 `busy`, without waiting.
pub fn packs_read<T>(packs: Option<T>) -> Result<T, ApiError> {
    packs.ok_or(ApiError::Busy)
}

impl LanguageJob<'_> {
    /// Takes MQTT's token, in the same step as the last look at what refuses: a restart or a
    /// factory reset (503 `busy`), then the charge; `take_token` giving none is `busy` too. The
    /// token comes back with the [`Download`], whose time starts at `now_ms`. Synchronous, so
    /// nothing is awaited between the look and the token.
    pub fn start<T>(
        &self,
        now_ms: u64,
        mqtt_enabled: bool,
        view: Option<&ChargerView<'_>>,
        take_token: impl FnOnce() -> Option<T>,
    ) -> Result<(T, Download), ApiError> {
        if self.slots().language_must_end() {
            return Err(ApiError::Busy);
        }
        charge_refusal(mqtt_enabled, view)?;
        let token = take_token().ok_or(ApiError::Busy)?;
        Ok((token, Download::new(now_ms)))
    }
}

/// The time of one download, from MQTT's token.
#[derive(Clone, Copy, Debug)]
pub struct Download {
    ends_at_ms: u64,
}

impl Download {
    fn new(token_at_ms: u64) -> Self {
        Self {
            ends_at_ms: token_at_ms.saturating_add(DOWNLOAD_MAX_MS),
        }
    }

    /// The milliseconds left, or what ends the download: a restart or a factory reset (503 `busy`),
    /// a charge with MQTT enabled, the time.
    pub fn check(
        &self,
        now_ms: u64,
        slots: &Slots,
        mqtt_enabled: bool,
        view: Option<&ChargerView<'_>>,
    ) -> Result<u64, ApiError> {
        if slots.language_must_end() {
            return Err(ApiError::Busy);
        }
        charge_refusal(mqtt_enabled, view)?;
        match self.ends_at_ms.saturating_sub(now_ms) {
            0 => Err(DownloadFailure::Timeout.into()),
            left_ms => Ok(left_ms),
        }
    }
}

/// Before the first erase: the announced size is one of a pack and the first range starts as gzip
/// data. Else 502 `download_failed`, reason `http`.
pub fn accept_pack(total: u32, first_range: &[u8]) -> Result<(), ApiError> {
    if total <= PACK_MAX_BYTES && first_range.starts_with(&[0x1f, 0x8b]) {
        Ok(())
    } else {
        Err(DownloadFailure::Http.into())
    }
}

/// The `ETag` of a stored pack, from its CRC and its length.
pub fn etag(crc: u32, len: u32) -> String<20> {
    use core::fmt::Write;
    let mut tag = String::new();
    // Cannot fail: two quotes, a dash and at most eight digits twice.
    let _ = write!(tag, "\"{crc:08x}-{len:x}\"");
    tag
}

#[cfg(test)]
mod tests;
