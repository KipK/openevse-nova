//! The two revision observers of the installer resources (change `m1-web-ui`, task 2.7, design
//! D17, `api::revision`): `installer.limits_rev` and `installer.system_rev` of the state.
//!
//! The observers live on the heap, boxed once at boot (`init`, from `http::init`), so they add
//! nothing to the static data that the core-0 stack margin is measured against (design D19, F44):
//! the statics here are one pointer. They are fed on core 0 only: by `state_context()` (each stream
//! poll and each `GET /state`) and by the `GET installer/limits` and `GET installer/system`
//! handlers; nothing else bumps them, because the documents change on both cores (`apply_pending`
//! on core 1, `saved` in the `config` task).
//!
//! Locks: the callers copy the document out of the config and applier locks (taken in that order,
//! released) and pass the copy here; the digest is computed before the observer's own short
//! critical section, so no hash runs under a lock. No `.await` lies between a caller's copy and
//! its observation, so on the single core-0 executor two observations are never reordered: an
//! older copy cannot be observed after a newer one and count a change that did not happen.

use alloc::boxed::Box;
use core::cell::{Cell, RefCell};

use api::installer::LimitsView;
use api::revision::{RevisionObserver, limits_digest, system_digest};
use config::SystemConfig;
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex as CS};

struct Revisions {
    limits: Mutex<CS, RefCell<RevisionObserver>>,
    system: Mutex<CS, RefCell<RevisionObserver>>,
}

/// The boxed observers: set once at boot, before the first HTTP task runs.
static REVISIONS: Mutex<CS, Cell<Option<&'static Revisions>>> = Mutex::new(Cell::new(None));

/// Box the observers on the heap. Call once, at boot, before the network tasks start.
pub fn init() {
    let revisions: &'static Revisions = Box::leak(Box::new(Revisions {
        limits: Mutex::new(RefCell::new(RevisionObserver::new())),
        system: Mutex::new(RefCell::new(RevisionObserver::new())),
    }));
    REVISIONS.lock(|r| r.set(Some(revisions)));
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

/// Record the system document just copied out of the config lock; the revision after it.
pub fn observe_system(system: &SystemConfig) -> u32 {
    let digest = system_digest(system);
    revisions().map_or(0, |r| observe(&r.system, digest))
}
