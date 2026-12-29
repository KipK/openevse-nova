//! The access by badge on core 0 (change `m4-rfid`, design D6), as `api::rfid` asks of its glue:
//! the one [`Enrollment`] beside the config manager, the reader task's polls and presentations, the
//! writer's completions and the documents of `installer/rfid`.
//!
//! All of it is synchronous, on the core-0 executor: nothing else runs between the start of an
//! addition and the ageing of a waiting tap, between a presentation and its staging, or between
//! a completion and its hand-on. The one wait, for a page's store, is the route's
//! (`installer_path`), under the PUT lock.
//!
//! No badge number is kept or logged here.

use core::cell::RefCell;

use api::error::ApiError;
use api::render::Reply;
use api::rfid::{self, AccessView, Enrollment, Presented};
use config::Completion;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_time::Instant;
use evse_core::screen::BadgeAddition;

use crate::config_task::{CONFIG_WAKE, read_config, with_config};
use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::shared::{SLOTS, rfid_reader_ready, rfid_scan_started};

/// Taken alone, or inside the config lock: never the other way round.
static ENROLLMENT: Mutex<CS, RefCell<Enrollment>> = Mutex::new(RefCell::new(Enrollment::new()));

/// The verdict of a page's staged change, latest wins: reset before the change is staged.
pub static RESULT: Signal<CS, Result<(), ApiError>> = Signal::new();

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

fn enrollment<R>(f: impl FnOnce(&mut Enrollment) -> R) -> R {
    ENROLLMENT.lock(|e| f(&mut e.borrow_mut()))
}

/// The reader task, after each poll: the addition expires, or fails with its reader.
pub fn tick() {
    let now = now_ms();
    enrollment(|e| e.tick(now, rfid_reader_ready(now)));
}

/// The reader task, for each new presentation and before any tap. `true`: the addition took it, it
/// operates nothing.
pub fn taken(number: &[u8]) -> bool {
    let now = now_ms();
    match with_config(|c| enrollment(|e| e.presented(c, &SLOTS, number, now))) {
        Some(Presented::Store) => {
            CONFIG_WAKE.signal(());
            true
        }
        Some(Presented::Taken) => true,
        // `None`: no manager, so no list either.
        Some(Presented::NotScanning) | None => false,
    }
}

/// The `config` task, for every completion: a page is given only what the addition did not take.
pub fn completed(completion: &Completion) {
    if !enrollment(|e| e.completed(completion, now_ms()))
        && let Some(result) = rfid::stored_result(completion)
    {
        RESULT.signal(result);
    }
}

/// `PUT installer/rfid`, up to the staging.
pub fn set_flags(required: bool, remote_start: bool) -> Result<(), ApiError> {
    let ready = rfid_reader_ready(now_ms());
    with_config(|c| rfid::set_flags(c, &SLOTS, required, remote_start, ready))
        .unwrap_or(Err(ApiError::Busy))
}

/// `POST installer/rfid/remove`, up to the staging.
pub fn remove(name: &str) -> Result<(), ApiError> {
    with_config(|c| rfid::remove(c, &SLOTS, name)).unwrap_or(Err(ApiError::Busy))
}

/// `POST installer/rfid/scan`: the wait starts and a tap still waiting for core 1 can only stop
/// from then on, with nothing in between.
pub fn start_scan(name: &str) -> Result<(), ApiError> {
    let now = now_ms();
    let ready = rfid_reader_ready(now);
    read_config(|c| enrollment(|e| e.start(c, &SLOTS, name, ready, now)))
        .unwrap_or(Err(ApiError::Busy))?;
    rfid_scan_started();
    Ok(())
}

/// `POST installer/rfid/cancel`.
pub fn cancel_scan() {
    enrollment(|e| e.cancel(now_ms()));
}

/// The `led` task: what the charger's display says of the addition, also with a stalled reader.
pub fn shown() -> Option<BadgeAddition> {
    let now = now_ms();
    let reader_ready = rfid_reader_ready(now);
    enrollment(|e| {
        e.tick(now, reader_ready);
        e.shown(now)
    })
}

/// The `installer/rfid` document as things are now, or the refusal in `result`. Rendered outside
/// the config lock, from a copy of the list (design D3 of `m1-firmware-integration`); not inlined,
/// so that the copy is never in a handler's future.
#[inline(never)]
pub fn document(result: Result<(), ApiError>, buf: &mut [u8]) -> Result<Reply, ApiError> {
    let now = now_ms();
    let reader_ready = rfid_reader_ready(now);
    let scan = enrollment(|e| {
        e.tick(now, reader_ready);
        e.status(now)
    });
    let (settings, record_ok) =
        read_config(|c| (c.rfid().clone(), c.rfid_policy().record_ok)).ok_or(ApiError::Busy)?;
    let view = AccessView {
        settings: &settings,
        record_ok,
        reader_ready,
        scan,
    };
    rfid::render_put(result, &view, buf).map_err(|_| ApiError::Busy)
}
