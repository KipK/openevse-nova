//! `installer/rfid` (change `m4-rfid`, design D6): the access settings, the badges, and the
//! [`Enrollment`], the one wait for a new badge. Sans-IO, like [`crate::installer`]: the glue owns
//! one [`Enrollment`] next to the config manager and feeds it.
//!
//! The number of a badge passes through [`Enrollment::presented`] straight to the manager: nothing
//! here keeps it, and no document, error or `Debug` can show it.
//!
//! What the glue does with it:
//! - `GET`: [`Enrollment::tick`], then [`render()`];
//! - `PUT` and `/remove`: [`set_flags`] or [`remove`], wake the writer, wait for
//!   [`stored_result`], then [`render_put`]; with a reply buffer under
//!   [`crate::render::STATE_BUF`], refuse before staging;
//! - `/scan`: [`Enrollment::start`], then `RfidShare::scan_started`; `/cancel`:
//!   [`Enrollment::cancel`]; both answer with [`render()`];
//! - the reader task: [`Enrollment::tick`] after each poll, [`Enrollment::presented`] for each
//!   presentation, before any tap is shared;
//! - the writer: every completion, as `ConfigManager::complete` or `next_op` gives it, to
//!   [`Enrollment::completed`], and only one it did not take to the page waiting for
//!   [`stored_result`];
//! - the display: [`Enrollment::tick`], then [`Enrollment::shown`].
//!
//! A completion has no ticket. What keeps one change from answering for another: the manager
//! refuses a change while one is staged, so the glue must reset the page's result signal and stage
//! in one step, and hand each completion on in the step that produced it, with no `.await`
//! between.

use core::fmt;

use config::{Completion, ConfigManager, RfidError, RfidSettings, BADGE_NAME_MAX};
use evse_core::screen::{BadgeAddition, UNKNOWN_BADGE_MS};
use heapless::String;
use serde::{Serialize, Serializer};

use crate::error::ApiError;
use crate::installer::resetting;
use crate::queue::Slots;
use crate::render::{self, BufferFull, Reply};

/// How long an addition waits for its badge.
pub const SCAN_MS: u64 = 60_000;

/// A 4-byte number starting with this is drawn at each presentation (ISO 14443-3).
const RANDOM_NUMBER_PREFIX: u8 = 0x08;

/// How the latest addition ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanResult {
    Added,
    AlreadyKnown,
    Expired,
    Cancelled,
    /// The store failed, the reader did, or the badge cannot be stored.
    Failed,
}

/// What [`Enrollment::presented`] made of a presentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presented {
    /// No addition runs: an ordinary tap, the glue matches and shares it.
    NotScanning,
    /// The addition consumed it: it operates nothing.
    Taken,
    /// Consumed, and a store is staged: wake the writer.
    Store,
}

struct Wait {
    name: String<BADGE_NAME_MAX>,
    until_ms: u64,
    /// The badge came: only its store's completion ends the wait.
    storing: bool,
}

/// The one addition: at most one wait, and the result of the latest ended one. Lost at a restart.
#[derive(Default)]
pub struct Enrollment {
    wait: Option<Wait>,
    result: Option<ScanResult>,
    /// The display says until then how it ended.
    shown_until_ms: u64,
}

/// No name.
impl fmt::Debug for Enrollment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Enrollment")
            .field("waiting", &self.wait.is_some())
            .field("result", &self.result)
            .finish()
    }
}

/// `scan` of the document: `left_s` while waiting, else `result`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ScanStatus {
    pub waiting: bool,
    pub left_s: Option<u32>,
    pub result: Option<ScanResult>,
}

impl Enrollment {
    pub const fn new() -> Enrollment {
        Enrollment {
            wait: None,
            result: None,
            shown_until_ms: 0,
        }
    }

    /// `/scan`: start the wait for the badge to store under `name`.
    pub fn start(
        &mut self,
        config: &ConfigManager,
        slots: &Slots,
        name: &str,
        reader_ready: bool,
        now_ms: u64,
    ) -> Result<(), ApiError> {
        if resetting(config, slots) {
            return Err(ApiError::Busy);
        }
        self.tick(now_ms, reader_ready);
        if self.wait.is_some() {
            return Err(ApiError::ScanRunning);
        }
        config.rfid_add_allowed(name).map_err(rfid_error)?;
        if !reader_ready {
            return Err(ApiError::ReaderUnavailable);
        }
        // Cannot fail: `rfid_add_allowed` bounds the length.
        let name = String::try_from(name).map_err(|_| ApiError::InvalidBody)?;
        self.wait = Some(Wait {
            name,
            until_ms: now_ms.saturating_add(SCAN_MS),
            storing: false,
        });
        self.result = None;
        Ok(())
    }

    /// `/cancel`, from any page. A badge already presented is being stored: too late.
    pub fn cancel(&mut self, now_ms: u64) {
        if self.wait.as_ref().is_some_and(|w| !w.storing) {
            self.end(ScanResult::Cancelled, now_ms);
        }
    }

    /// Ends a wait that lasted [`SCAN_MS`], or whose reader failed.
    pub fn tick(&mut self, now_ms: u64, reader_ready: bool) {
        let Some(wait) = self.wait.as_ref().filter(|w| !w.storing) else {
            return;
        };
        if now_ms >= wait.until_ms {
            self.end(ScanResult::Expired, now_ms);
        } else if !reader_ready {
            self.end(ScanResult::Failed, now_ms);
        }
    }

    /// A badge was presented to a working reader.
    pub fn presented(
        &mut self,
        config: &mut ConfigManager,
        slots: &Slots,
        number: &[u8],
        now_ms: u64,
    ) -> Presented {
        self.tick(now_ms, true);
        let Some(wait) = self.wait.as_mut() else {
            // The display is this tap's from now on.
            self.shown_until_ms = 0;
            return Presented::NotScanning;
        };
        if wait.storing {
            return Presented::Taken;
        }
        let result = if config.rfid().slot_of(number).is_some() {
            ScanResult::AlreadyKnown
        } else if matches!(number, [RANDOM_NUMBER_PREFIX, _, _, _]) || resetting(config, slots) {
            ScanResult::Failed
        } else if config.stage_rfid_add(&wait.name, number).is_ok() {
            wait.storing = true;
            return Presented::Store;
        } else {
            ScanResult::Failed
        };
        self.end(result, now_ms);
        Presented::Taken
    }

    /// Every completion of the config manager, in order. While this wait is storing no other
    /// change can be staged, so the next RFID completion is its own. Whether it was: a page's
    /// change must not be answered with it.
    pub fn completed(&mut self, completion: &Completion, now_ms: u64) -> bool {
        if !self.wait.as_ref().is_some_and(|w| w.storing) {
            return false;
        }
        let result = match completion {
            Completion::RfidStored => ScanResult::Added,
            Completion::RfidRefused => ScanResult::Failed,
            _ => return false,
        };
        self.end(result, now_ms);
        true
    }

    pub fn status(&self, now_ms: u64) -> ScanStatus {
        ScanStatus {
            waiting: self.wait.is_some(),
            left_s: self.wait.as_ref().map(|w| {
                let left_s = w.until_ms.saturating_sub(now_ms).div_ceil(1000);
                u32::try_from(left_s).unwrap_or(u32::MAX)
            }),
            result: self.result,
        }
    }

    /// What the charger's display says of it: the wait, then how it ended, for a while or until the
    /// next tap. Nothing of a cancelled one: whoever cancelled knows.
    pub fn shown(&self, now_ms: u64) -> Option<BadgeAddition> {
        if self.wait.is_some() {
            return Some(BadgeAddition::Waiting);
        }
        if now_ms >= self.shown_until_ms {
            return None;
        }
        match self.result? {
            ScanResult::Added => Some(BadgeAddition::Added),
            ScanResult::AlreadyKnown => Some(BadgeAddition::AlreadyStored),
            ScanResult::Expired | ScanResult::Failed => Some(BadgeAddition::NotAdded),
            ScanResult::Cancelled => None,
        }
    }

    fn end(&mut self, result: ScanResult, now_ms: u64) {
        self.wait = None;
        self.result = Some(result);
        self.shown_until_ms = now_ms.saturating_add(UNKNOWN_BADGE_MS);
    }
}

/// `PUT installer/rfid`, run by the task that owns `config`. Turning protection on needs a working
/// reader (and, by `config`, a badge); nothing else does, so that a failed reader never holds a
/// unit closed.
pub fn set_flags(
    config: &mut ConfigManager,
    slots: &Slots,
    required: bool,
    remote_start: bool,
    reader_ready: bool,
) -> Result<(), ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    let enables = required && !config.rfid().required();
    // Without a badge, `config` says so first.
    if enables && !reader_ready && config.rfid().badges().next().is_some() {
        return Err(ApiError::ReaderUnavailable);
    }
    config
        .stage_rfid_flags(required, remote_start)
        .map_err(rfid_error)
}

/// `POST installer/rfid/remove`, as [`set_flags`].
pub fn remove(config: &mut ConfigManager, slots: &Slots, name: &str) -> Result<(), ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    config.stage_rfid_remove(name).map_err(rfid_error)
}

/// The outcome of a staged change, from the manager's completions; `None` for others.
pub fn stored_result(completion: &Completion) -> Option<Result<(), ApiError>> {
    match completion {
        Completion::RfidStored => Some(Ok(())),
        Completion::RfidRefused => Some(Err(ApiError::StorageError)),
        _ => None,
    }
}

fn rfid_error(e: RfidError) -> ApiError {
    match e {
        RfidError::Resetting | RfidError::Busy => ApiError::Busy,
        RfidError::NotClaimed => ApiError::PinNotSet,
        RfidError::ImageNotConfirmed => ApiError::ImageNotConfirmed,
        RfidError::Damaged => ApiError::SettingsUnreadable,
        RfidError::Invalid(_) => ApiError::InvalidBody,
        // `Known` is of a number, which only a presentation gives.
        RfidError::NameTaken | RfidError::Known => ApiError::NameTaken,
        RfidError::Full => ApiError::ListFull,
        RfidError::NoBadge | RfidError::LastBadge => ApiError::BadgeRequired,
        RfidError::UnknownName => ApiError::NotFound,
    }
}

/// What the `installer/rfid` document is made of.
pub struct AccessView<'a> {
    pub settings: &'a RfidSettings,
    /// `ConfigManager::rfid_policy().record_ok`.
    pub record_ok: bool,
    pub reader_ready: bool,
    pub scan: ScanStatus,
}

#[derive(Serialize)]
struct RfidDoc<'a> {
    required: bool,
    remote_start: bool,
    reader_ok: bool,
    record_ok: bool,
    scan: ScanStatus,
    badges: Names<'a>,
}

struct Names<'a>(&'a RfidSettings);

impl Serialize for Names<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.badges().map(|(_, name)| name))
    }
}

/// `GET installer/rfid`, and the answer of `/scan` and `/cancel`.
pub fn render(view: &AccessView<'_>, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let document = RfidDoc {
        required: view.settings.required(),
        remote_start: view.settings.remote_start(),
        reader_ok: view.reader_ready,
        record_ok: view.record_ok,
        scan: view.scan,
        badges: Names(view.settings),
    };
    render::json(200, &document, buf)
}

/// The answer of a `PUT` or a removal: the document once stored, else the error.
pub fn render_put(
    result: Result<(), ApiError>,
    view: &AccessView<'_>,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    match result {
        Ok(()) => render(view, buf),
        Err(e) => render::error(e, buf),
    }
}
