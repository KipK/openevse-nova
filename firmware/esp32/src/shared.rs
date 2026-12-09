//! Cross-core statics of design D3, the ones the flash owner needs (task 2.3). The control turn
//! (task 3.1) and the supervisor (task 6.1) use the same items; the other D3 rows arrive with
//! the tasks that use them.

use core::sync::atomic::AtomicU32;

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;

/// Wakes the core-1 control turn (D3: raised after a push to `CMD`, `DOORBELL` or
/// `WALL_CLOCK`, and by `ParkedFlash` before each flash operation, D7). Latest wins.
pub static CORE1_WAKE: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// Completed core-1 control turns: bumped (wrapping) by the control loop at the end of every
/// turn (D4 step 8). `ParkedFlash` waits for it to move before each operation (D7), the
/// supervisor feeds the watchdog only while it moves (D9).
pub static CORE1_ALIVE: AtomicU32 = AtomicU32::new(0);
