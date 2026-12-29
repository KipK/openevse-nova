//! Keeps a transfer with the badge reader whole (change `m4-reader-bus-guard`): the PN532 has no
//! reset line, and one that blocks its bus answers again only after a power cut. A long transfer
//! needs this executor several times within its 100 ms: a reset, a flash operation or a step of PIN
//! hashing (tens of ms each) must not fall in one.
//!
//! The reader takes the bus for each transfer ([`transfer`]); the restart, the flash writes and
//! erases and the hashing take it to keep it quiet ([`quiet`]). Core 0 only.

use embassy_sync::mutex::{Mutex, MutexGuard};
use embassy_time::{Duration, with_timeout};

use crate::raw_lock::CriticalSectionRawMutex as CS;

/// Longest wait for the end of a transfer: more than one on a stuck line (100 ms) with the bus
/// cleared before and after it (50 ms each).
const QUIET_WAIT: Duration = Duration::from_millis(250);

static BUS: Mutex<CS, ()> = Mutex::new(());

/// No other side uses the bus while this lives.
pub type Held = MutexGuard<'static, CS, ()>;

/// The bus for one transfer of the reader.
#[cfg_attr(not(any(rfid_driver, feature = "test-hooks")), allow(dead_code))]
pub async fn transfer() -> Held {
    BUS.lock().await
}

/// No transfer until the result is dropped. `None` when one did not end within [`QUIET_WAIT`]: the
/// caller goes on, a stuck reader must not hold a restart, the store of an Off nor a login.
pub async fn quiet() -> Option<Held> {
    with_timeout(QUIET_WAIT, BUS.lock()).await.ok()
}
