//! The memory of the access point's services (change `m6-ap-memory`): the DHCP and DNS server of
//! `ap_dhcp` and each of the three HTTP connections of `http` is a task reduced to [`run`], which
//! takes one heap block while the access point runs (D1) and gives it back once it has stopped and
//! the service has ended (D2: at once for DHCP and DNS, between two clients for HTTP). No memory is
//! kept for them: they take their blocks down to the HTTP floor, like a client, DHCP and DNS first
//! (D3).

use core::sync::atomic::{AtomicUsize, Ordering};

use alloc::boxed::Box;
use embassy_time::{Duration, Timer};
use log::warn;

use crate::http::try_box_with;

/// How often the services look at the access point, and try again for their memory. The `wifi` task
/// publishes a flag only: a signal would have four waiters and one waker (`net`, module doc).
const POLL: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Service {
    /// DHCP and DNS.
    Addresses,
    /// One HTTP connection.
    Http,
}

/// Blocks held now, by service. Written on core 0 only, like every counter here.
static ADDRESSES_HELD: AtomicUsize = AtomicUsize::new(0);
static HTTP_HELD: AtomicUsize = AtomicUsize::new(0);
/// Bytes of the blocks held now, and of the four blocks (`/debug/stats`).
#[cfg(feature = "test-hooks")]
pub static HELD_BYTES: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "test-hooks")]
pub static TOTAL_BYTES: AtomicUsize = AtomicUsize::new(0);

/// Whether an HTTP connection of the access point is listening or serving (`validity`, D3b).
pub fn http_listening() -> bool {
    HTTP_HELD.load(Ordering::Relaxed) > 0
}

/// Ends once the access point is off (at once if it is).
pub async fn stopped() {
    while crate::wifi::ap_running() {
        Timer::after(POLL).await;
    }
}

/// The task of one service, for ever: while the access point runs, `make`'s future in a heap block
/// of its own, to its end. Nothing here ends the service: it ends by itself once the access point is
/// off, and goes on with the same block if it is back before that. Without memory it is tried again,
/// with one warning until it gets it or the access point stops.
///
/// HTTP waits for the DHCP server to have its block, the largest: a phone without an address could
/// not use the page, and an image would be confirmed on it.
pub async fn run<F: Future<Output = ()>>(service: Service, make: impl Fn() -> F) -> ! {
    let blocks = match service {
        Service::Addresses => &ADDRESSES_HELD,
        Service::Http => &HTTP_HELD,
    };
    #[cfg(feature = "test-hooks")]
    TOTAL_BYTES.fetch_add(size_of::<F>(), Ordering::Relaxed);
    let mut warned = false;
    loop {
        if !crate::wifi::ap_running() {
            warned = false;
        } else if service == Service::Http
            && (cfg!(feature = "force-ap-no-page") || ADDRESSES_HELD.load(Ordering::Relaxed) == 0)
        {
            // Its turn has not come; never on test images with `force-ap-no-page`.
        } else if let Ok(future) = try_box_with((), |()| make()) {
            warned = false;
            blocks.fetch_add(1, Ordering::Relaxed);
            #[cfg(feature = "test-hooks")]
            HELD_BYTES.fetch_add(size_of::<F>(), Ordering::Relaxed);
            Box::into_pin(future).await;
            #[cfg(feature = "test-hooks")]
            HELD_BYTES.fetch_sub(size_of::<F>(), Ordering::Relaxed);
            blocks.fetch_sub(1, Ordering::Relaxed);
        } else if !warned {
            warned = true;
            warn!(
                "ap: no memory for a {} B service, trying again",
                size_of::<F>()
            );
        }
        Timer::after(POLL).await;
    }
}
