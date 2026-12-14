//! The controller's firmware and RAPI version strings (change `m1-web-ui`, task 3.1, A5): core 1
//! publishes what the link's last `$GV` reading holds, next to the snapshot, and core 0 reads it
//! for `GET /api/v1/info` and the stream's `info` message. No new RAPI traffic: the link reads
//! `$GV` itself.
//!
//! The strings are a few bytes, but the holder is boxed on the heap at boot (`init`, before core 1
//! starts), so it adds one pointer to the static data that the core-0 stack margin is measured
//! against (design D19, F44). Both sides take the critical section for one copy and never across
//! an `.await`. Core 1 writes only when the strings changed, so a steady controller costs a
//! comparison per publish.

use alloc::boxed::Box;
use core::cell::{Cell, RefCell};

use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex as CS};
use heapless::String;
use rapi::typed::Version;

/// The strings of one `$GV` reading, at the link's own bounds (24 B and 16 B; the link's
/// `heapless` is another major version than this crate's, so they are copied through `&str`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControllerStrings {
    pub firmware: String<24>,
    pub rapi: String<16>,
}

struct Holder(Mutex<CS, RefCell<Option<ControllerStrings>>>);

/// The boxed holder: set once at boot, before core 1 runs.
static HOLDER: Mutex<CS, Cell<Option<&'static Holder>>> = Mutex::new(Cell::new(None));

/// Box the holder. Call once, at boot, before core 1 starts (a second call leaks one empty
/// holder and replaces the first, which nothing has written yet).
pub fn init() {
    let holder: &'static Holder = Box::leak(Box::new(Holder(Mutex::new(RefCell::new(None)))));
    HOLDER.lock(|h| h.set(Some(holder)));
}

fn holder() -> Option<&'static Holder> {
    HOLDER.lock(|h| h.get())
}

/// Core 1: publish the link's last `$GV` reading (`None`: none yet, nothing changes).
pub fn publish(version: Option<&Version>) {
    let (Some(version), Some(holder)) = (version, holder()) else {
        return;
    };
    holder.0.lock(|slot| {
        let mut slot = slot.borrow_mut();
        let unchanged = slot.as_ref().is_some_and(|s| {
            s.firmware.as_str() == version.firmware.as_str()
                && s.rapi.as_str() == version.rapi.as_str()
        });
        if !unchanged
            // The bounds are the link's own (24 B and 16 B): a string that does not fit is not
            // published rather than cut.
            && let (Ok(firmware), Ok(rapi)) = (
                String::try_from(version.firmware.as_str()),
                String::try_from(version.rapi.as_str()),
            )
        {
            *slot = Some(ControllerStrings { firmware, rapi });
        }
    });
}

/// Core 0: the strings of the last reading, `None` before the first.
pub fn read() -> Option<ControllerStrings> {
    holder().and_then(|h| h.0.lock(|slot| slot.borrow().clone()))
}
