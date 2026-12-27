//! What core 0 knows of the controller: its firmware and RAPI version strings (change `m1-web-ui`,
//! task 3.1, A5) and its health (change `m3-controller-health`, D3), for `GET /api/v1/info` and the
//! stream's `info` message, and its own settings for `installer/controller` (change
//! `m3-cable-current-detection`, D9). Core 1 publishes what the link last read, next to the
//! snapshot, and core 0 reads it. No RAPI traffic of its own.
//!
//! The values are small, but the holder is boxed on the heap at boot (`init`, before core 1
//! starts), so it adds one pointer to the static data that the core-0 stack margin is measured
//! against (design D19, F44). Both sides take the critical section for one copy and never across
//! an `.await`. Core 1 copies the strings only when they changed; the health and the
//! settings are copied on each publish.

use alloc::boxed::Box;
use core::cell::{Cell, RefCell};

use api::controller::ControllerView;
use embassy_sync::blocking_mutex::Mutex;
use evse_core::charger::ControllerHealth;
use heapless::String;
use rapi::typed::Version;

use crate::raw_lock::CriticalSectionRawMutex as CS;

/// The strings of one `$GV` reading.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControllerStrings {
    pub firmware: String<24>,
    pub rapi: String<16>,
}

#[derive(Default)]
struct Published {
    /// `None` until the first `$GV` reading.
    strings: Option<ControllerStrings>,
    /// `None` until core 1's first publish.
    health: Option<ControllerHealth>,
    /// `None` until core 1's first publish.
    view: Option<ControllerView>,
}

struct Holder(Mutex<CS, RefCell<Published>>);

/// The boxed holder: set once at boot, before core 1 runs.
static HOLDER: Mutex<CS, Cell<Option<&'static Holder>>> = Mutex::new(Cell::new(None));

/// Box the holder. Call once, at boot, before core 1 starts (a second call leaks one empty
/// holder and replaces the first, which nothing has written yet).
pub fn init() {
    let holder: &'static Holder = Box::leak(Box::new(Holder(Mutex::new(RefCell::default()))));
    HOLDER.lock(|h| h.set(Some(holder)));
}

fn holder() -> Option<&'static Holder> {
    HOLDER.lock(|h| h.get())
}

/// Core 1: publish the health and the link's last `$GV` reading (`None`: none yet, the strings do
/// not change).
pub fn publish(version: Option<&Version>, health: ControllerHealth) {
    let Some(holder) = holder() else {
        return;
    };
    holder.0.lock(|slot| {
        let mut slot = slot.borrow_mut();
        slot.health = Some(health);
        let Some(version) = version else {
            return;
        };
        let unchanged = slot
            .strings
            .as_ref()
            .is_some_and(|s| s.firmware == version.firmware && s.rapi == version.rapi);
        if !unchanged {
            slot.strings = Some(ControllerStrings {
                firmware: version.firmware.clone(),
                rapi: version.rapi.clone(),
            });
        }
    });
}

/// Core 1: publish the controller's settings, with every snapshot and before the outcome of an
/// installer command (`Slots::installer_from_link`).
pub fn publish_view(view: ControllerView) {
    if let Some(holder) = holder() {
        holder.0.lock(|slot| slot.borrow_mut().view = Some(view));
    }
}

/// Core 0: the controller's settings, `None` before core 1's first publish.
pub fn view() -> Option<ControllerView> {
    holder().and_then(|h| h.0.lock(|slot| slot.borrow().view))
}

/// Core 0: the strings and the health of one publish, `None` before the first `$GV` reading.
pub fn read() -> Option<(ControllerStrings, ControllerHealth)> {
    holder().and_then(|h| {
        h.0.lock(|slot| {
            let slot = slot.borrow();
            slot.strings.clone().zip(slot.health)
        })
    })
}

/// Core 0: warning `safety_check_disabled`, which does not wait for the version strings.
pub fn safety_check_disabled() -> bool {
    holder().is_some_and(|h| {
        h.0.lock(|slot| {
            slot.borrow()
                .health
                .is_some_and(|health| health.safety_check_disabled())
        })
    })
}
