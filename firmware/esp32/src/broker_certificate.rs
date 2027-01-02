//! The stored certificate of the MQTT broker, from the flash to one connection (change `m6-mqtt-tls`,
//! design D3). Core 0 only.
//!
//! [`stored`] asks, in the MQTT task; [`answer`] reads, in the `config` task, which owns the flash, and
//! hands the copy over in the same step: no other task ever sees it without an owner. It is counted in
//! `mqtt::held_bytes` from that step to its drop. An attempt that ends while it waits withdraws its
//! question, and drops an answer already given.
//!
//! No answer is given while a certificate is being stored or removed. The end of that job is a change of
//! the settings, which ends the attempt (`mqtt::completed`).

use core::sync::atomic::{AtomicBool, Ordering};

use alloc::vec::Vec;
use api::mqtt::reconnect::ErrorKind;
use config::CERTIFICATE_MAX;
use embassy_futures::block_on;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, with_timeout};
use nvs_map::{Certificate, CertificateArea};

use crate::config_task::{CONFIG_WAKE, read_config};
use crate::http::HEAP_FLOOR_BYTES;
use crate::mqtt::Held;
use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::storage::Records;

/// The `config` task answers within a few flash calls. Past this, the attempt is given up.
const ANSWER_MAX: Duration = Duration::from_secs(10);

static ASKED: AtomicBool = AtomicBool::new(false);
static ANSWER: Signal<CS, Answer> = Signal::new();

/// `None`: no certificate is stored.
type Answer = Result<Option<Stored>, ErrorKind>;

pub struct Stored {
    pub der: Vec<u8>,
    _held: Held,
}

struct Question;

impl Drop for Question {
    fn drop(&mut self) {
        ASKED.store(false, Ordering::Release);
        ANSWER.try_take();
    }
}

/// The certificate as stored now. A damaged one is [`ErrorKind::TlsCertificate`]: nobody is trusted
/// then, and no connection is opened.
pub async fn stored() -> Answer {
    let _question = Question;
    ASKED.store(true, Ordering::Release);
    CONFIG_WAKE.signal(());
    with_timeout(ANSWER_MAX, ANSWER.wait())
        .await
        .unwrap_or(Err(ErrorKind::Timeout))
}

/// A certificate is being stored or removed: the one of this attempt may be gone from the flash.
pub fn changing() -> bool {
    read_config(|c| c.certificate_busy()).unwrap_or(false)
}

/// Answers a question, if there is one; `false` when not. Not awaited by the caller, whose future is
/// static memory: a read of the flash never waits.
#[inline(never)]
pub fn answer(map: Option<&mut Records>, area: Option<CertificateArea>) -> bool {
    if !ASKED.load(Ordering::Acquire) || changing() {
        return false;
    }
    ASKED.store(false, Ordering::Release);
    let found = match (map, area) {
        // The admission counted it, but others may have taken memory since.
        _ if crate::heap::free() < HEAP_FLOOR_BYTES + CERTIFICATE_MAX => Certificate::NoMemory,
        (Some(map), Some(area)) => {
            let mut load = || block_on(area.load(&mut map.outside()));
            // A call that failed reads as damaged: once more, or 60 s go by without the readings.
            match load() {
                Certificate::Damaged => load(),
                found => found,
            }
        }
        // No place for a certificate: none can have been stored.
        _ => Certificate::None,
    };
    ANSWER.signal(match found {
        Certificate::None => Ok(None),
        Certificate::Stored(der) => Ok(Some(Stored {
            _held: Held::new(der.capacity()),
            der,
        })),
        Certificate::Damaged => Err(ErrorKind::TlsCertificate),
        Certificate::NoMemory => Err(ErrorKind::NoMemory),
    });
    true
}
