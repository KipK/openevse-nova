//! The critical-section raw mutex of this crate's mutexes, signals, channels and pipe: the same lock as
//! `embassy-sync`'s `CriticalSectionRawMutex`, with its entry and exit out of line, because inlined they were
//! copied at every use (change `shared-locks`, design D1).

use critical_section::RestoreState;
use embassy_sync::blocking_mutex::raw::RawMutex;

pub struct CriticalSectionRawMutex(());

/// **Never while the flash is off** (design D3): `enter` and `exit` run from flash. So no lock of this crate
/// in what a flash call runs: the closures given to `flash.rs`'s `exclusive` and all they call, and
/// `hold_handler` on core 1.
#[inline(never)]
fn enter() -> RestoreState {
    // SAFETY: `lock` alone calls this, and pairs it with one `exit` on the same core, in reverse order of
    // entry when locks nest.
    unsafe { critical_section::acquire() }
}

#[inline(never)]
fn exit(state: RestoreState) {
    // SAFETY: `state` comes from the matching `enter` (see there).
    unsafe { critical_section::release(state) }
}

// SAFETY: `f` runs inside the global critical section, which excludes the other core and every interrupt that
// can take a lock, as the mutex of `embassy-sync` does. A panic in `f` never returns here: it restarts the unit.
unsafe impl RawMutex for CriticalSectionRawMutex {
    const INIT: Self = Self(());

    fn lock<R>(&self, f: impl FnOnce() -> R) -> R {
        let state = enter();
        let result = f();
        exit(state);
        result
    }
}
