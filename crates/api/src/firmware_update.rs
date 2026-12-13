//! `POST /api/v1/installer/firmware` (OpenSpec change `m1-ota`, design D2, D4, D5): the body-less
//! admission of an upload, the update latch with its `Switched` state, the foreign-image rule,
//! and the wire types of the 202. Pure and sans-IO: the glue streams the body, owns the flash
//! and the clocks, and passes plain figures in.
//!
//! **Order of refusals** ([`admit`], design D2), the first that applies:
//! 1. 403 (Host, Origin); 2. 404, 405; 3. 400 (framing, query), 411;
//! 4. 413 `image_too_large`, or 409 `ota_unavailable` while the OTA state is not published;
//! 5. 415; 6. access control: 401 (header bound, session), 409 (PIN state), 429 (lockout, a
//!    verification or a PIN write running);
//! 7. admission, cheap checks first, before the PIN is hashed: 409 `ota_unavailable`, 503 `busy`
//!    (a factory reset holds its latch), 409 `update_in_progress`, 409 `image_not_confirmed`,
//!    503 `too_many_clients`, 503 `busy` (heap);
//! 8. the step-up PIN: 401 `pin_required` (not counted), then the hash: 401 `wrong_pin`
//!    (counted).
//!
//! A refusal at any step drops what the steps before it took: the lockout slot (uncounted), the
//! update latch and the hub slot. [`Held::matched`] is the only way to an [`Upload`], and it
//! needs the [`PinMatched`] proof of the PIN check that [`admit`] returned.
//!
//! **Glue obligations** (firmware `http.rs`, `config_task.rs`, tasks 3.1 and 3.2):
//! - branch on `POST` and [`PATH`] before `read_body`, call [`admit`] with the headers, drive the
//!   returned [`PinCheck`] as the factory reset does (`hash` outside the lock, then
//!   `InstallerAuth::settle_pin_check`), and give its `Matched` proof to [`Held::matched`];
//! - hold the [`Upload`] for the life of the request, whatever happens: its drop releases the
//!   latch and the hub slot;
//! - the final foreign check, in the `config` task, is [`final_vehicle_check`] on a link snapshot
//!   taken after `Link::request_status_now`, with the request time on the link's clock;
//! - at the switch, call [`Upload::switch`] before the `otadata` erase: it refuses with 503 `busy`
//!   while a factory reset holds its latch, and moves to `Switched` in the same step. Report the
//!   stepper's outcome on the returned [`Switching`]: `Switched` or `Unrestored` →
//!   [`Switching::switched`], which returns the only [`Restart`] a switch can mint; `Restored` →
//!   [`Switching::restored`], which releases the latch. The firmware's `reset_path::Held` must
//!   gain `Held::restart(Restart)` (architecture re-pass A5), so that no other path can produce a
//!   restart token.

use core::cell::Cell;

use heapless::Vec;
use rapi::link::{Health, Snapshot as LinkSnapshot};
use serde::Serialize;

use crate::error::ApiError;
use crate::guard::{self, HostPolicy};
use crate::installer_auth::{InstallerAuth, PinCheck};
use crate::lockout::PinMatched;
use crate::queue::Slots;
use crate::render::{self, BufferFull, Reply};
use crate::reset::Restart;
use crate::state::FirmwareProgress;
use crate::ws::{Client, Hub, Interface};

/// The one route of this module.
pub const PATH: &[u8] = b"/api/v1/installer/firmware";
/// The only query parameter, and its only value (design D2).
pub const CONFIRM_FOREIGN: &[u8] = b"confirm=foreign-image";
/// Longest `Nova-Installer-Pin` value: the base64 of a 32 B PIN, padded.
pub const MAX_PIN_HEADER: usize = 44;
/// A buffer that holds any 202: two 32 B strings, each byte escaped to six, plus the envelope.
pub const ACCEPTED_BUF: usize = 512;
/// How long the final foreign check waits for a reading taken after its request (design D5).
pub const FINAL_CHECK_WAIT_MS: u64 = 1000;

/// What the glue read of `Content-Length` (design D2): a repeated or malformed one, or a
/// `Transfer-Encoding`, is `Malformed` (400, the existing framing check); no header is 411.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentLength {
    Absent,
    Malformed,
    Bytes(u64),
}

/// The plain values of one upload request, taken by the glue before the body.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub method: &'a [u8],
    pub path: &'a [u8],
    /// Raw query string, empty when none.
    pub query: &'a [u8],
    pub host: Option<&'a [u8]>,
    pub origin: Option<&'a [u8]>,
    pub content_type: Option<&'a [u8]>,
    pub authorization: Option<&'a [u8]>,
    /// The raw `Nova-Installer-Pin` value (base64 of the PIN).
    pub installer_pin: Option<&'a [u8]>,
    pub content_length: ContentLength,
}

/// A slot of the OTA layout, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub offset: u32,
    pub size: u32,
}

/// The OTA state the `Marker` publishes once at boot (design D4); the HTTP task reads only this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OtaState {
    /// The slot an update writes (the `ota_N` that is not running); `None` when the table does
    /// not have exactly two OTA app slots and one `otadata`.
    pub target: Option<Slot>,
    /// `FlashStorage::capacity()`.
    pub flash_capacity: u32,
    /// `otadata` selects the running slot in the valid or undefined state, or is blank with the
    /// first slot running.
    pub confirmed: bool,
}

impl OtaState {
    /// The target slot, when it exists and ends within the flash.
    fn usable_target(&self) -> Option<Slot> {
        self.target
            .filter(|s| u64::from(s.offset) + u64::from(s.size) <= u64::from(self.flash_capacity))
    }
}

/// The heap figures of the rule of design D4, measured by the glue (task 4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heap {
    pub free_bytes: u32,
    /// The work block plus the boxed upload future.
    pub work_block_bytes: u32,
    /// `CACHE_HOT_RESERVE` + the hot cache lines + the cache slot table: what must remain.
    pub reserve_bytes: u32,
}

impl Heap {
    /// The block is taken only if the heap after it still covers the reserve.
    pub fn allows(&self) -> bool {
        u64::from(self.free_bytes)
            >= u64::from(self.work_block_bytes) + u64::from(self.reserve_bytes)
    }
}

/// Where the update stands (design D2). `Switched` lasts until the restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Uploading,
    Switched,
}

/// One update at a time. Owned by one executor context like [`Hub`].
#[derive(Debug)]
pub struct UpdateLatch {
    phase: Cell<Phase>,
}

impl UpdateLatch {
    pub const fn new() -> Self {
        Self {
            phase: Cell::new(Phase::Idle),
        }
    }

    /// Takes the latch, or 409 `update_in_progress` (also once switched: the restart is due).
    fn take(&self) -> Result<UpdateGuard<'_>, ApiError> {
        if self.phase.get() != Phase::Idle {
            return Err(ApiError::UpdateInProgress);
        }
        self.phase.set(Phase::Uploading);
        Ok(UpdateGuard { latch: self })
    }
}

impl Default for UpdateLatch {
    fn default() -> Self {
        Self::new()
    }
}

/// Releases the latch on every exit path, unless the boot slot was switched.
#[derive(Debug)]
struct UpdateGuard<'a> {
    latch: &'a UpdateLatch,
}

impl Drop for UpdateGuard<'_> {
    fn drop(&mut self) {
        if self.latch.phase.get() == Phase::Uploading {
            self.latch.phase.set(Phase::Idle);
        }
    }
}

/// The glue's live view of the unit at the time of the request.
pub struct Unit<'a> {
    /// `None` until the `Marker`'s first sample published it.
    pub ota: Option<OtaState>,
    /// `storage::read_only()`, read live.
    pub storage_read_only: bool,
    /// The network the request came through.
    pub interface: Interface,
    pub heap: Heap,
    pub slots: &'a Slots,
    pub hub: &'a Hub,
    pub latch: &'a UpdateLatch,
}

/// An admitted upload whose PIN is not proven yet. Dropping it undoes the admission.
#[must_use = "dropping it ends the admission"]
#[derive(Debug)]
pub struct Held<'a>(Upload<'a>);

impl<'a> Held<'a> {
    /// The PIN check matched: the upload may stream.
    pub fn matched(self, _proof: PinMatched) -> Upload<'a> {
        self.0
    }
}

/// An authorised upload. It holds the update latch and a hub slot until dropped.
pub struct Upload<'a> {
    guard: UpdateGuard<'a>,
    _slot: Client<'a>,
    total_bytes: u32,
    target: Slot,
    foreign_confirmed: bool,
}

impl core::fmt::Debug for Upload<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Upload")
            .field("total_bytes", &self.total_bytes)
            .finish_non_exhaustive()
    }
}

impl<'a> Upload<'a> {
    /// `Content-Length`: the image's size, within the target slot.
    pub fn total_bytes(&self) -> u32 {
        self.total_bytes
    }

    /// The slot to write.
    pub fn target(&self) -> Slot {
        self.target
    }

    /// The request carried `confirm=foreign-image`.
    pub fn foreign_confirmed(&self) -> bool {
        self.foreign_confirmed
    }

    /// Progress for the state document.
    pub fn progress(&self, received_bytes: u32) -> FirmwareProgress {
        FirmwareProgress {
            received_bytes,
            total_bytes: self.total_bytes,
        }
    }

    /// The `otadata` entry is about to be erased, written, then read back. Refused with 409
    /// `ota_unavailable` if the storage has become read-only (checked again at the switch,
    /// design D4), and 503 `busy` if a factory reset holds its latch (nothing switched; its own
    /// restart follows). Otherwise the latch moves to `Switched` in the same step, which refuses
    /// a factory reset and a new upload, and the [`Switching`] that ends it comes back.
    pub fn switch<'s>(
        self,
        slots: &'s Slots,
        storage_read_only: bool,
    ) -> Result<Switching<'s>, ApiError>
    where
        'a: 's,
    {
        if storage_read_only {
            return Err(ApiError::OtaUnavailable);
        }
        slots.enter_switched()?;
        let latch = self.guard.latch;
        latch.phase.set(Phase::Switched);
        Ok(Switching { latch, slots })
    }
}

/// A switch whose `otadata` calls have begun (design D7). The latch is `Switched` from before the
/// erase: from then on the inactive sector may hold an entry the bootloader would boot. Dropped
/// without an outcome, it stays `Switched` until the restart, the safe side for an unknown
/// `otadata`; the glue reports the stepper's outcome on it.
#[must_use = "report the outcome of the switch"]
#[derive(Debug)]
pub struct Switching<'a> {
    latch: &'a UpdateLatch,
    slots: &'a Slots,
}

impl Switching<'_> {
    /// The entry was read back (`Progress::Switched`), or the restore failed
    /// (`Progress::Unrestored`, treated as switched): the latch stays `Switched` until the
    /// restart, and the restart token comes back.
    pub fn switched(self) -> Restart {
        Restart::for_switch()
    }

    /// The restore read the inactive entry back blank (`Progress::Restored`): `otadata` selects
    /// the running image as before, so a factory reset and a new upload are allowed again, and no
    /// restart follows (safety review 2.8, item 1).
    pub fn restored(self) {
        self.slots.leave_switched();
        self.latch.phase.set(Phase::Idle);
    }
}

/// Admission of an upload, before any body byte is read (see the module documentation).
/// `now_ms` is the monotonic clock of the lockout and the sessions.
pub fn admit<'a>(
    policy: &HostPolicy,
    req: &Request<'_>,
    unit: &Unit<'a>,
    auth: &mut InstallerAuth,
    now_ms: u64,
) -> Result<(PinCheck, Held<'a>), ApiError> {
    guard::check_host_origin(policy, req.host, req.origin)?;
    if req.path != PATH {
        return Err(ApiError::NotFound);
    }
    if req.method != b"POST" {
        return Err(ApiError::MethodNotAllowed);
    }
    let length = match req.content_length {
        ContentLength::Malformed => return Err(ApiError::InvalidBody),
        ContentLength::Absent => return Err(ApiError::LengthRequired),
        ContentLength::Bytes(n) => n,
    };
    let foreign_confirmed = parse_query(req.query)?;
    let ota = unit.ota.ok_or(ApiError::OtaUnavailable)?;
    if let Some(slot) = ota.usable_target() {
        if length > u64::from(slot.size) {
            return Err(ApiError::ImageTooLarge {
                max_bytes: slot.size,
            });
        }
    }
    check_octet_stream(req.content_type)?;
    guard::check_authorization_len(req.authorization)?;
    let (check, held) =
        auth.begin_firmware_update(req.authorization, req.installer_pin, now_ms, || {
            admission(unit, &ota, length, foreign_confirmed)
        })?;
    Ok((check, Held(held)))
}

/// Step 7: the cheap checks, in the order of design D2. The latch and the hub slot taken here
/// are released by their drop on a refusal further down.
fn admission<'a>(
    unit: &Unit<'a>,
    ota: &OtaState,
    length: u64,
    foreign_confirmed: bool,
) -> Result<Upload<'a>, ApiError> {
    let target = match ota.usable_target() {
        Some(t) if !unit.storage_read_only => t,
        _ => return Err(ApiError::OtaUnavailable),
    };
    if unit.slots.is_latched() {
        return Err(ApiError::Busy);
    }
    let guard = unit.latch.take()?;
    if !ota.confirmed {
        return Err(ApiError::ImageNotConfirmed);
    }
    let slot = unit.hub.admit_upload(unit.interface)?;
    if !unit.heap.allows() {
        return Err(ApiError::Busy);
    }
    Ok(Upload {
        guard,
        _slot: slot,
        // The length passed the 413 check against a `u32` size.
        total_bytes: u32::try_from(length).map_err(|_| ApiError::OtaUnavailable)?,
        target,
        foreign_confirmed,
    })
}

/// `confirm=foreign-image` or nothing; any other query is 400 `invalid_body` (design D2).
pub fn parse_query(query: &[u8]) -> Result<bool, ApiError> {
    match query {
        [] => Ok(false),
        CONFIRM_FOREIGN => Ok(true),
        _ => Err(ApiError::InvalidBody),
    }
}

/// Exactly `application/octet-stream`, case-insensitive, no parameters.
fn check_octet_stream(content_type: Option<&[u8]>) -> Result<(), ApiError> {
    match content_type {
        Some(ct)
            if ct
                .trim_ascii()
                .eq_ignore_ascii_case(b"application/octet-stream") =>
        {
            Ok(())
        }
        _ => Err(ApiError::UnsupportedMediaType),
    }
}

/// Decodes a `Nova-Installer-Pin` value: standard base64 with padding, at most
/// [`MAX_PIN_HEADER`] bytes, decoding to 1 to 32 bytes. `None` for anything else, which is 401
/// `pin_required` and counts nothing. Total: no input panics.
pub fn decode_pin(header: &[u8]) -> Option<Vec<u8, 32>> {
    if header.is_empty() || header.len() > MAX_PIN_HEADER || !header.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::new();
    let quads = header.len() / 4;
    // The length is a multiple of 4, so there is no remainder.
    for (i, quad) in header.as_chunks::<4>().0.iter().enumerate() {
        let pad = if i + 1 == quads {
            quad.iter().rev().take_while(|&&b| b == b'=').count()
        } else {
            0
        };
        if pad > 2 {
            return None;
        }
        let mut acc = 0u32;
        for &b in &quad[..4 - pad] {
            acc = (acc << 6) | u32::from(sextet(b)?);
        }
        acc <<= 6 * pad as u32;
        let bytes = acc.to_be_bytes();
        // Canonical padding: the bits that padding drops are zero.
        if acc & ((1 << (8 * pad)) - 1) != 0 {
            return None;
        }
        for &b in &bytes[1..4 - pad] {
            out.push(b).ok()?;
        }
    }
    Some(out)
}

fn sextet(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

// ---- the foreign-image rule (design D5) ----------------------------------------------------

/// `ECVF_EV_CONNECTED`, vflags bit 0x0100 (controller `J1772EvseController.h`). Valid only with
/// the pilot not at N12, which the sleeping state keeps.
const VFLAG_EV_CONNECTED: u16 = 0x0100;
const STATE_A: u8 = 0x01;
const STATE_B: u8 = 0x02;
const STATE_C: u8 = 0x03;
const STATE_SLEEPING: u8 = 0xFE;

/// May a foreign image be switched to, from the link's latest readings (design D5)? Allowed:
/// state 0x01 or 0xFE, each with the EV-connected flag clear, on a link that is up and a reading no
/// older than `max_age_ms`. 409 `vehicle_connected` for 0x02, 0x03, or the flag set in 0x01 or 0xFE;
/// 409 `controller_state_unknown` for everything else (link not up, no or old reading, 0x00,
/// 0xFF, faults). Both the state and the vflags must be fresh.
pub fn vehicle_check(
    link: &LinkSnapshot,
    health: Health,
    now_ms: u64,
    max_age_ms: u64,
) -> Result<(), ApiError> {
    if health != Health::Up {
        return Err(ApiError::ControllerStateUnknown);
    }
    let (Some(state), Some(vflags)) = (link.state, link.vflags) else {
        return Err(ApiError::ControllerStateUnknown);
    };
    let fresh = |at_ms: u64| {
        now_ms
            .checked_sub(at_ms)
            .is_some_and(|age| age <= max_age_ms)
    };
    if !fresh(state.observed_at_ms) || !fresh(vflags.observed_at_ms) {
        return Err(ApiError::ControllerStateUnknown);
    }
    match state.value {
        STATE_B | STATE_C => Err(ApiError::VehicleConnected),
        // Any sign of a vehicle refuses, so the flag counts in state A too (owner rule).
        STATE_A | STATE_SLEEPING if vflags.value & VFLAG_EV_CONNECTED != 0 => {
            Err(ApiError::VehicleConnected)
        }
        STATE_A | STATE_SLEEPING => Ok(()),
        _ => Err(ApiError::ControllerStateUnknown),
    }
}

/// Where the final check stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalCheck {
    /// No vehicle on a reading taken after the request: the switch may proceed.
    Clear,
    /// No reading since the request yet; ask again until [`FINAL_CHECK_WAIT_MS`] has passed.
    Waiting,
}

/// The check just before the switch (design D5). `requested_at_ms` is when the glue asked the
/// link for a new `$GS` (`Link::request_status_now`), on the link's clock. Only the reply to a
/// `$GS` sent at or after it counts ([`LinkSnapshot::status_sent_at_ms`]), with a state and
/// vflags both received within [`FINAL_CHECK_WAIT_MS`] of it; an older reading is never used.
/// A reply received after the request to a `$GS` sent before it (a poll in flight then) does not
/// count, nor does an `$AT` alone: either may describe the controller before the request (safety
/// review 2.8, item 2). An `$AT` received after a counted reply is newer than it (the controller
/// sends its frames in order), so its values are used. Without such a reading the check is
/// [`FinalCheck::Waiting`] until the wait is over, then 409 `controller_state_unknown`. A reading
/// that arrives answers as [`vehicle_check`] does.
pub fn final_vehicle_check(
    link: &LinkSnapshot,
    health: Health,
    now_ms: u64,
    requested_at_ms: u64,
    max_age_ms: u64,
) -> Result<FinalCheck, ApiError> {
    if health != Health::Up {
        return Err(ApiError::ControllerStateUnknown);
    }
    let window_end = requested_at_ms.saturating_add(FINAL_CHECK_WAIT_MS);
    let in_window = |at_ms: u64| (requested_at_ms..=window_end).contains(&at_ms);
    let asked_after = link
        .status_sent_at_ms
        .is_some_and(|sent_ms| sent_ms >= requested_at_ms);
    let received = asked_after
        && matches!(
            (link.state, link.vflags),
            (Some(s), Some(v)) if in_window(s.observed_at_ms) && in_window(v.observed_at_ms)
        );
    if !received {
        return if now_ms >= window_end {
            Err(ApiError::ControllerStateUnknown)
        } else {
            Ok(FinalCheck::Waiting)
        };
    }
    vehicle_check(link, health, now_ms, max_age_ms).map(|()| FinalCheck::Clear)
}

// ---- wire types -----------------------------------------------------------------------------

/// The 202 of an accepted upload. The strings come from the app descriptor, 32 B at most, with
/// non-UTF-8 bytes replaced by the glue.
#[derive(Serialize)]
struct AcceptedDoc<'a> {
    project: &'a str,
    version: &'a str,
    foreign: bool,
}

/// `202 {"project", "version", "foreign"}`, sent after the switch.
pub fn render_accepted(
    project: &str,
    version: &str,
    foreign: bool,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    render::json(
        202,
        &AcceptedDoc {
            project,
            version,
            foreign,
        },
        buf,
    )
}

#[cfg(test)]
mod tests;
