//! The revision observers of the installer resources (change `m1-web-ui`, task 2.7, design
//! D17, `api::revision`): `installer.limits_rev`, `installer.system_rev`,
//! `installer.shedding_rev` and `installer.solar_rev` of the state, and `schedule.rev` of the user
//! resource (`m2-schedule-boost` D9), fed by `state_context()` and `GET /schedule`.
//!
//! The observers live on the heap, boxed once at boot (`init`, from `http::init`), so they add
//! nothing to the static data that the core-0 stack margin is measured against (design D19, F44):
//! the statics here are one pointer. They are fed on core 0 only: by `state_context()` (each stream
//! poll, each `GET /state`, and the MQTT task through `http::state_context` each time it looks at
//! what is due) and by the `GET` handlers of the four resources; nothing else bumps them, because
//! the documents change on both cores (`apply_pending` on core 1, `saved` in the `config` task).
//!
//! Limits: the callers copy the `LimitsView` (12 bytes, no secret) out of the config and applier
//! locks (taken in that order, released) and pass the copy here; the digest is computed before
//! the observer's own short critical section, so no hash runs under a lock.
//!
//! System: the record holds the station password, so no render path copies it. The digest of the
//! record is kept here instead (`SYSTEM_DIGEST`), computed from one copy of the record taken
//! outside the render paths: at boot (`init`) and when the `config` task has adopted a stored
//! record (`refresh_system_digest`, from `deliver`, before the PUT is answered); the hash runs
//! after the config lock is released. `state_context()` and the `GET` of its three documents
//! (`installer/system`, `.../voltage`, `.../host-names`) read that one digest, so they always
//! agree: a change shows from the refresh on, in the state and in a later GET alike, and never as a
//! spurious A, B, A. No `.await` lies between reading a digest and observing it, so on the single
//! core-0 executor observations are never reordered.

use alloc::boxed::Box;
use core::cell::{Cell, RefCell};

use api::installer::LimitsView;
use api::revision::{
    RevisionObserver, limits_digest, schedule_digest, shedding_digest, solar_digest, system_digest,
};
use embassy_sync::blocking_mutex::Mutex;
use evse_core::schedule::Schedule;
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::Settings as Solar;

use crate::config_task::with_config;
use crate::raw_lock::CriticalSectionRawMutex as CS;

struct Revisions {
    limits: Mutex<CS, RefCell<RevisionObserver>>,
    system: Mutex<CS, RefCell<RevisionObserver>>,
    shedding: Mutex<CS, RefCell<RevisionObserver>>,
    solar: Mutex<CS, RefCell<RevisionObserver>>,
    schedule: Mutex<CS, RefCell<RevisionObserver>>,
    /// `system_digest` of the record the manager holds (as of the last refresh).
    system_digest: Mutex<CS, Cell<u64>>,
}

/// The boxed observers: set once at boot, before the first HTTP task runs.
static REVISIONS: Mutex<CS, Cell<Option<&'static Revisions>>> = Mutex::new(Cell::new(None));

/// Box the observers on the heap and take the digest of the stored system record. Call once, at
/// boot, after the configuration manager is installed and before the network tasks start.
pub fn init() {
    let revisions: &'static Revisions = Box::leak(Box::new(Revisions {
        limits: Mutex::new(RefCell::new(RevisionObserver::new())),
        system: Mutex::new(RefCell::new(RevisionObserver::new())),
        shedding: Mutex::new(RefCell::new(RevisionObserver::new())),
        solar: Mutex::new(RefCell::new(RevisionObserver::new())),
        schedule: Mutex::new(RefCell::new(RevisionObserver::new())),
        system_digest: Mutex::new(Cell::new(0)),
    }));
    REVISIONS.lock(|r| r.set(Some(revisions)));
    refresh_system_digest();
}

fn revisions() -> Option<&'static Revisions> {
    REVISIONS.lock(|r| r.get())
}

fn observe(observer: &Mutex<CS, RefCell<RevisionObserver>>, digest: u64) -> u32 {
    observer.lock(|o| o.borrow_mut().observe(digest))
}

/// Record the limits document just copied out of its locks; the revision after it. 0 before
/// `init` (no handler runs then).
pub fn observe_limits(view: &LimitsView) -> u32 {
    let digest = limits_digest(view);
    revisions().map_or(0, |r| observe(&r.limits, digest))
}

/// Record the shedding settings just copied out of the config lock; the revision after it. Fed
/// by `state_context()`, which sees a stored record, and by the `GET installer/shedding` handler.
pub fn observe_shedding(settings: &Shedding) -> u32 {
    let digest = shedding_digest(settings);
    revisions().map_or(0, |r| observe(&r.shedding, digest))
}

/// Record the solar settings and the refresh delay just copied out of the config lock; the
/// revision after it. Fed like [`observe_shedding`].
pub fn observe_solar(settings: &Solar, refresh_delay_s: u16) -> u32 {
    let digest = solar_digest(settings, refresh_delay_s);
    revisions().map_or(0, |r| observe(&r.solar, digest))
}

/// Record the schedule just copied out of the config lock; the revision after it. Fed like
/// [`observe_shedding`].
pub fn observe_schedule(schedule: &Schedule) -> u32 {
    let digest = schedule_digest(schedule);
    revisions().map_or(0, |r| observe(&r.schedule, digest))
}

/// Take the digest of the record the manager holds now. One copy of the record, taken under the
/// config lock and hashed after it; it lives on this call's stack only. Call from the `config`
/// task when it adopts a stored record, and at boot.
pub fn refresh_system_digest() {
    let Some(revisions) = revisions() else { return };
    let Some(system) = with_config(|c| c.system().clone()) else {
        return;
    };
    let digest = system_digest(&system);
    revisions.system_digest.lock(|d| d.set(digest));
}

/// Record the system record's digest as of the last refresh; the revision after it. Fed by
/// `state_context()` and by the `GET` handlers of its three documents (`installer/system`,
/// `.../voltage`, `.../host-names`), which read the same digest.
pub fn observe_system() -> u32 {
    revisions().map_or(0, |r| {
        let digest = r.system_digest.lock(|d| d.get());
        observe(&r.system, digest)
    })
}
