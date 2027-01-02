//! The `config` task on core 0 (change `m1-firmware-integration`, design D2, D5, D8; task 2.4):
//! the flash writer loop of m1-config D1 over the record map on `ParkedFlash`.
//!
//! Ownership: the task owns the record map (the one flash owner, design D7), the two sectors
//! of the session history (`m4-session-history`) and the one of the broker certificate
//! (`m6-mqtt-tls` D2), outside the map's range. The
//! `ConfigManager` and the `InstallerAuth` sit in core-0 statics behind short blocking locks,
//! because the HTTP handlers stage into them (design D5); nothing holds either lock across an
//! `.await`, and the lock order is config → applier (design D3). Every flash operation runs
//! with no lock held.
//!
//! One turn, on every wake (a new snapshot, `CONFIG_WAKE`, the manager's deadline):
//! 1. the latest snapshot: `CONFIG_OBSERVED_AT` is set first, whatever the manager does with
//!    it (the restart wait reads it, design D5), then `observe_user` and `observe_energy`
//!    (core 1's meter counters, `m2-phases-energy-meter` D1);
//! 2. `SLOTS.erase_ordered()` → `factory_reset(now)` (idempotent; the only path to it);
//! 3. `poll_write` until nothing is due: a `Step::Run` is performed on flash and reported with
//!    `done`, a `Step::Report` is delivered as is. A `Step::History`, given when no operation is
//!    due, is one flash call ([`history_step`]), and so is a `Step::Certificate`
//!    ([`certificate_step`]); then back to step 1 at once: the latest snapshot
//!    and every operation due (an Off commanded during it) go before the next one and before what
//!    follows here (`m4-session-history` D4). A snapshot published during a store sends the task
//!    back to step 1 too while a row or a step of the certificate may start, so that an Off applied
//!    then goes before it. Each
//!    completion is delivered, in the order the manager produced it and before the next
//!    `poll_write`, to `InstallerAuth::completed`, `Applier::completed` (then `SUBMIT_WAKE` while
//!    an apply is pending), the input token's waiter (`token_path::RESULT`), the system, AP password,
//!    shedding and solar PUT waiters
//!    ([`SYSTEM_RESULT`], [`AP_PASSWORD_RESULT`],
//!    [`SHEDDING_RESULT`], [`SOLAR_RESULT`], stored shedding or solar settings also reaching
//!    core 1); the meter job waiters'
//!    [`ENERGY_RESULT`] is fed under the very manager lock of `done` or `poll_write`, with the
//!    meter's total as the job left it; no `.await` sits between a `done` and its delivery, so a
//!    stored access change reaches the cell of core 1 (`m4-rfid` D7) before a badge can be matched
//!    with the new list;
//! 4. once `reset_complete()`: a restart request, once ([`crate::restart`]);
//! 5. the firmware update in progress (change `m1-ota`, [`crate::ota`]): one flash call, then
//!    back to step 1, so the latest snapshot is observed and every configuration `Op` due runs
//!    before its next call (design D6), until it waits for the upload, the final vehicle check or
//!    its restart deadline; before it, the read of the broker certificate that an encrypted connection
//!    waits for ([`crate::broker_certificate`]), then the one flash call of a language pack that a request waits for,
//!    or one read of the packs once the control loop runs ([`crate::pack_path`]), then back to step 1
//!    as after any other;
//! 6. the image-validity sample, about once a second: after 30 s of healthy running the one
//!    `otadata` mark ([`crate::validity`], design D9), made here because this task owns the flash.
//!
//! The task wakes on a new snapshot, `CONFIG_WAKE`, the earliest deadline (the manager's, the
//! sample's, the update's: a sector call, the final check, the restart 3000 ms after a switch) or
//! a request of the upload ([`crate::ota::Mailbox`]).
//!
//! Cancellation: the task never ends; an operation in flight runs to completion (the map's
//! rule). Reboot: everything here is rebuilt from the stored records and the stored sessions
//! (`storage::boot`); sessions not written yet are forgotten.
//!
//! In read-only mode (a map corrupted at boot, latched at run time, or no usable `nvs`) every
//! operation on the map is answered `done(ok = false)` without a flash access (`storage::perform`),
//! and the manager retries as it would after any failure. A broker certificate is then refused
//! before it is staged (`installer_path`); a store already begun goes on, outside the map.

use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use alloc::boxed::Box;
use api::energy::EnergyResults;
use api::error::ApiError;
use api::input_token::stored_result;
use api::installer::{ap_password_result, shedding_result, solar_result, system_result};
use api::installer_auth::InstallerAuth;
use config::{CertificateOp, Completion, ConfigManager, HistoryOp, HistoryResult, RecordKey, Step};
use embassy_futures::select::{Either4, select4};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_time::{Instant, Timer};
use log::{info, warn};
use nvs_map::{CertificateArea, HistoryStore};
use static_cell::StaticCell;

use crate::ota::{Mailbox, Next, ToConfig, Updater};
use crate::pack_path::Keeper;
use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::shared::{
    APPLIER, CONFIG_OBSERVED_AT, CORE1_WAKE, SLOTS, SNAPSHOT_TO_CONFIG, SUBMIT_WAKE, WAKE_OPTIONS,
    publish_rfid, published_user, store_grid_settings,
};
use crate::storage::{self, Records};

/// Storage of the manager, see [`CONFIG`].
static CONFIG_CELL: StaticCell<ConfigManager> = StaticCell::new();

/// The configuration manager, set once at boot (`install`) from the records `storage::boot`
/// read (`load`), before core 1 starts. Core 0 only. A critical-section mutex because a static
/// needs a `Sync` lock; every hold is a short sans-IO call (no flash, no `.await`).
///
/// The manager itself sits in a [`StaticCell`] and the slot holds a reference, so the slot starts as
/// all zeros (`.bss`). An `Option<ConfigManager>` that starts as `None` is not all zeros (a niche
/// tag), so the whole 5.8 KB would sit in `.data` and be stored in the image (m2-mqtt-client D2, 5.9).
pub static CONFIG: Mutex<CS, RefCell<Option<&'static mut ConfigManager>>> =
    Mutex::new(RefCell::new(None));

/// Storage of the PIN state, see [`INSTALLER_AUTH`].
static AUTH_CELL: StaticCell<InstallerAuth> = StaticCell::new();

/// The installer PIN and sessions, built at boot from the same state as `CONFIG`. Core 0 only.
/// No PBKDF2 step runs under this lock (`auth.rs`). Held by reference for the reason of `CONFIG`.
pub static INSTALLER_AUTH: Mutex<CS, RefCell<Option<&'static mut InstallerAuth>>> =
    Mutex::new(RefCell::new(None));

/// The verdict of the staged system PUT (`api::installer::system_result`), latest wins. The
/// handler resets it before it stages, so an abandoned PUT's result is never read as its own.
pub static SYSTEM_RESULT: Signal<CS, Result<(), ApiError>> = Signal::new();

/// The verdict of the staged AP password PUT (`api::installer::ap_password_result`, task 5.11),
/// as `SYSTEM_RESULT`. Its own signal: an abandoned system PUT's verdict must not answer it.
pub static AP_PASSWORD_RESULT: Signal<CS, Result<(), ApiError>> = Signal::new();

/// The outcomes of the staged meter reset and import jobs (`m2-phases-energy-meter` D7, task 5.4),
/// fed by `write_due` under the manager lock of each completion (`record_energy`), polled by the
/// waiting handler (`energy_path` says why a poll rather than a `Signal`). Bounded
/// (`api::energy::EnergyResults`). Core 0 only.
pub static ENERGY_RESULT: Mutex<CS, RefCell<EnergyResults>> =
    Mutex::new(RefCell::new(EnergyResults::new()));

/// The verdict of the staged shedding PUT (`api::installer::shedding_result`), as `SYSTEM_RESULT`.
pub static SHEDDING_RESULT: Signal<CS, Result<(), ApiError>> = Signal::new();

/// The verdict of the staged solar PUT (`api::installer::solar_result`), as `SYSTEM_RESULT`.
pub static SOLAR_RESULT: Signal<CS, Result<(), ApiError>> = Signal::new();

/// Raised by core-0 code that wants a config turn now, e.g. when the factory reset's
/// `EraseOrder` is dropped (design D5), when an installer or system PUT staged its write (task 5.5)
/// or when a PIN write staged its credentials (task 5.6). The task also re-checks on every
/// snapshot (≤ 500 ms).
pub static CONFIG_WAKE: Signal<CS, ()> = Signal::new();

/// A configuration `Op` (a whole map store or erase, garbage collection included), a step of the
/// session history, one of the broker certificate or a change of a language pack is in flight: the
/// restart wait does not cut it (design D5). Between two calls of a language: `Slots::language_runs`.
pub static OP_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// Configuration `Op`s, history, certificate and language steps run since boot (wraps): the final check of a foreign
/// switch starts again when one ran after its request (`m1-ota`, safety re-pass of 2.8).
pub static OPS_RUN: AtomicU32 = AtomicU32::new(0);

pub fn ops_run() -> u32 {
    OPS_RUN.load(Ordering::Acquire)
}

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// Boot (`storage::boot`): the manager from the stored records, moved to its static without
/// passing through `main`'s frame. Call once (a second call panics in `StaticCell::init_with`, a
/// boot-time invariant).
///
/// Never inlined, like the other boot steps that build a large value (`install`,
/// `control::build`, `http::init`): inlined, the 5.8 KB value and its copies sit in the frame of
/// `main`'s poll function, under everything that `main` calls (m2-load-shedding task 0.3a).
#[inline(never)]
pub fn load(stored: &[(RecordKey, &[u8])], device_id: [u8; 3]) -> &'static mut ConfigManager {
    CONFIG_CELL.init_with(|| ConfigManager::load(stored, device_id))
}

/// Boot, before core 1 starts: the PIN state from the loaded configuration, then both to their
/// slots. Never inlined, see `load`.
#[inline(never)]
pub fn install(config: &'static mut ConfigManager) {
    let auth = AUTH_CELL.init(InstallerAuth::from_config(config));
    INSTALLER_AUTH.lock(|a| *a.borrow_mut() = Some(auth));
    CONFIG.lock(|c| *c.borrow_mut() = Some(config));
}

/// `f` on the manager, which it can only read; `None` only before `install`.
pub fn read_config<R>(f: impl FnOnce(&ConfigManager) -> R) -> Option<R> {
    let mut f = Some(f);
    let mut result = None;
    visit_config(&mut |c| {
        if let Some(f) = f.take() {
            result = Some(f(c));
        }
    });
    result
}

/// The lock and the check of [`read_config`], once for all its callers (change `shared-locks`, D2).
#[inline(never)]
fn visit_config(f: &mut dyn FnMut(&ConfigManager)) {
    CONFIG.lock(|c| {
        if let Some(c) = c.borrow().as_deref() {
            f(c);
        }
    });
}

/// `f` on the manager; `None` only before `install`.
pub fn with_config<R>(f: impl FnOnce(&mut ConfigManager) -> R) -> Option<R> {
    let mut f = Some(f);
    let mut result = None;
    change_config(&mut |c| {
        if let Some(f) = f.take() {
            result = Some(f(c));
        }
    });
    result
}

/// As [`visit_config`], for [`with_config`].
#[inline(never)]
fn change_config(f: &mut dyn FnMut(&mut ConfigManager)) {
    CONFIG.lock(|c| {
        if let Some(c) = c.borrow_mut().as_deref_mut() {
            f(c);
        }
    });
}

/// Step 3's delivery of one completion. Kinds that a receiver does not handle are ignored by
/// it, so every completion goes to all three.
// One caller: out of line for the image size only (change `shared-locks`).
#[inline(never)]
fn deliver(completion: Completion) {
    info!("config: {:?}", completion);
    // Stored first, then shared with core 1, before the request is answered (`m4-rfid` D7). A
    // failed store shares nothing.
    if matches!(completion, Completion::RfidStored)
        && let Some((policy, revoked)) = with_config(|c| (c.rfid_policy(), c.take_rfid_revoked()))
    {
        publish_rfid(policy, revoked);
    }
    // To the addition that waits for this store, else to the page that staged it (`api::rfid`).
    crate::rfid_path::completed(&completion);
    // Before the PUT is answered: a state or a GET after that sees the stored record's digest
    // (`m1-web-ui` D17). Taken here, not in a render path, so the record is copied only on a store.
    if matches!(completion, Completion::SystemStored) {
        crate::revision::refresh_system_digest();
        // This task finishes the store even if the HTTP client has gone away.
        if let Some(options) = read_config(|c| c.system().wake) {
            WAKE_OPTIONS.lock(|pending| pending.set(Some(options)));
            CORE1_WAKE.signal(());
        }
    }
    INSTALLER_AUTH.lock(|a| {
        if let Some(auth) = a.borrow_mut().as_mut() {
            auth.completed(completion);
        }
    });
    // A PIN write waiting for its credentials completion polls again (task 5.6).
    if matches!(
        completion,
        Completion::CredentialsStored | Completion::CredentialsRefused
    ) {
        crate::auth::PIN_WAKE.signal(());
    }
    let apply_pending = APPLIER.lock(|a| {
        let mut applier = a.borrow_mut();
        applier.completed(now_ms(), &completion);
        applier.apply_pending()
    });
    // The `installer_submit` task rings the doorbell to core 1 (design D5, task 5.5).
    if apply_pending {
        SUBMIT_WAKE.signal(());
    }
    if let Some(result) = system_result(&completion) {
        SYSTEM_RESULT.signal(result);
    }
    if let Some(result) = ap_password_result(&completion) {
        AP_PASSWORD_RESULT.signal(result);
    }
    if let Some(result) = stored_result(&completion) {
        crate::token_path::RESULT.signal(result);
    }
    // Core 1 acts on stored settings only, from its next turn; before the PUT is answered
    // (`m2-load-shedding` D8). A solar store also writes the shared refresh delay.
    if matches!(
        completion,
        Completion::SheddingStored | Completion::SolarStored
    ) {
        read_config(store_grid_settings);
    }
    if let Some(result) = shedding_result(&completion) {
        SHEDDING_RESULT.signal(result);
    }
    if let Some(result) = solar_result(&completion) {
        SOLAR_RESULT.signal(result);
    }
    // The MQTT settings applier and the PUT's verdict (`m2-mqtt-client` D7, I3).
    crate::mqtt::completed(&completion);
}

/// The meter job outcomes, under the manager lock that produced `completion` (in `done` or
/// `poll_write`): a stored job's total is read before any later energy is observed.
fn record_energy(config: &ConfigManager, completion: &Completion) {
    if matches!(
        completion,
        Completion::EnergyStored { .. } | Completion::EnergyRefused { .. }
    ) {
        ENERGY_RESULT.lock(|r| r.borrow_mut().completed(completion, config.energy_meter()));
    }
}

/// Step 1: the latest published snapshot (observing one twice is harmless).
// One caller: out of line for the image size only (change `shared-locks`).
#[inline(never)]
fn observe() {
    let Some((snapshot, user)) = published_user() else {
        return;
    };
    // Truncated to the atomic's width; the restart wait compares with wrapping arithmetic.
    CONFIG_OBSERVED_AT.store(snapshot.read_at_ms as u32, Ordering::Release);
    #[cfg(feature = "test-hooks")]
    crate::hooks::note_observed_mode(&snapshot);
    let utc_s = crate::sntp::unix_s().and_then(|s| u32::try_from(s).ok());
    let observation = with_config(|c| {
        let now = now_ms();
        let limit = user.session_limit.map(|view| view.limit);
        if user.settings_asked {
            c.user_settings_asked();
        }
        c.observe_user(now, &snapshot.state.settings, limit, user.start_given);
        // Core 1's counters (m2-phases-energy-meter D1): a snapshot not later than the last
        // one is ignored by the meter, so observing one twice is harmless here too.
        c.observe_energy(now, snapshot.read_at_ms, &snapshot.state.energy, utc_s)
    });
    if observation.is_some_and(|o| o.rebaselined) {
        warn!(
            "config: energy counters jumped implausibly at {} ms, new baseline",
            snapshot.read_at_ms
        );
    }
}

/// One flash call of the session history, like a store for the restart wait and for the update's
/// final check. `done_history` is always called: until then the manager gives no step at all.
async fn history_step(
    map: Option<&mut Records>,
    history: Option<&mut HistoryStore>,
    op: HistoryOp,
) {
    OPS_RUN.fetch_add(1, Ordering::AcqRel);
    OP_IN_FLIGHT.store(true, Ordering::Release);
    #[cfg(feature = "test-hooks")]
    crate::hooks::before_history_step(&op).await;
    let result = match (map, history) {
        (Some(map), Some(history)) => history.perform(&mut map.outside(), &op).await,
        // Not given without them: `restore_history` was not called.
        _ => HistoryResult::Failed,
    };
    with_config(|c| c.done_history(now_ms(), result));
    OP_IN_FLIGHT.store(false, Ordering::Release);
    match (op, result) {
        (HistoryOp::Store(_), HistoryResult::Done) => info!("history: session stored"),
        (HistoryOp::Store(_), HistoryResult::RowLeft) => {
            info!("history: sector erased for the next sessions")
        }
        (HistoryOp::Store(_), HistoryResult::Failed) => {
            warn!("history: session not stored, tried again after the next meter save")
        }
        (HistoryOp::Erase { sector }, HistoryResult::Failed) => warn!(
            "history: erase of sector {sector} failed; after 3 failures the reset goes on and old sessions may show again"
        ),
        (HistoryOp::Erase { sector }, _) => info!("history: sector {sector} erased"),
    }
}

/// One flash call on the sector of the broker certificate, as [`history_step`]. The store goes on
/// from one call to the next in the manager: a client that left changes nothing.
async fn certificate_step(
    map: Option<&mut Records>,
    area: Option<CertificateArea>,
    mut op: CertificateOp,
) -> Option<Completion> {
    OPS_RUN.fetch_add(1, Ordering::AcqRel);
    OP_IN_FLIGHT.store(true, Ordering::Release);
    #[cfg(feature = "test-hooks")]
    crate::hooks::before_certificate_step(&op).await;
    let call = !matches!(op, CertificateOp::Check);
    let ok = match (map, area) {
        (Some(map), Some(area)) => area.perform(&mut map.outside(), &mut op).await,
        // Not given without them: `restore_certificate` was not called.
        _ => false,
    };
    let completion = with_config(|c| c.done_certificate(now_ms(), op, ok)).flatten();
    OP_IN_FLIGHT.store(false, Ordering::Release);
    if call && !ok {
        warn!("certificate: a flash call failed");
    }
    completion
}

/// Step 3: every step due now. `true`: the caller goes back to step 1, after a step of the session
/// history or of the broker certificate, or when a new snapshot waits.
async fn write_due(
    map: &mut Option<Records>,
    history: &mut Option<HistoryStore>,
    certificate: Option<CertificateArea>,
) -> bool {
    while let Some(step) = with_config(|c| {
        let step = c.poll_write(now_ms());
        if let Some(Step::Report(completion)) = &step {
            record_energy(c, completion);
        }
        step
    })
    .flatten()
    {
        let completion = match step {
            Step::Report(c) => Some(c),
            Step::History(op) => {
                history_step(map.as_mut(), history.as_mut(), op).await;
                return true;
            }
            Step::Certificate(op) => {
                if let Some(c) = certificate_step(map.as_mut(), certificate, op).await {
                    deliver(c);
                }
                return true;
            }
            Step::Run(op) => {
                // m2-mqtt-client D7 "Keys before the mark": every record kind keeps an item
                // once the image is marked (`validity.rs` confirms it from this task), never
                // before. Read at the point of use, no await before the store; never undone.
                if with_config(|c| c.is_image_confirmed()) == Some(true)
                    && let Some(map) = map.as_mut()
                {
                    map.keep_every_kind();
                }
                OPS_RUN.fetch_add(1, Ordering::AcqRel);
                OP_IN_FLIGHT.store(true, Ordering::Release);
                #[cfg(feature = "test-hooks")]
                crate::hooks::note_store(op.key(), None);
                let result = storage::perform(map.as_mut(), &op).await;
                #[cfg(feature = "test-hooks")]
                crate::hooks::note_store(op.key(), Some(result.ok));
                let c = with_config(|c| {
                    let completion = c.done(now_ms(), op.key(), result);
                    if let Some(completion) = &completion {
                        record_energy(c, completion);
                    }
                    completion
                })
                .flatten();
                OP_IN_FLIGHT.store(false, Ordering::Release);
                c
            }
        };
        if let Some(c) = completion {
            deliver(c);
        }
        // An Off applied during this step goes before a row (m4-session-history D4) or a step of the
        // certificate. Only with one to come: else the next operation would wait for one more turn.
        if SNAPSHOT_TO_CONFIG.signaled()
            && read_config(|c| c.history_may_start() || c.certificate_busy()) == Some(true)
        {
            return true;
        }
    }
    false
}

/// `config` (core 0): see the module doc. `map` is `None` without a usable `nvs` partition.
#[embassy_executor::task]
pub async fn config_task(
    mut map: Option<Records>,
    mut history: Option<HistoryStore>,
    certificate: Option<CertificateArea>,
    mailbox: &'static Mailbox,
    mut packs: Box<Keeper>,
) -> ! {
    info!(
        "config: task running, storage {}",
        match &map {
            Some(m) if !m.is_read_only() => "writable",
            Some(_) => "read-only",
            None => "absent",
        }
    );
    let mut restart_requested = false;
    let mut updater = Updater::new(mailbox);
    // On the heap, not in this future (static memory, design D14); without memory: never marked.
    let mut image = crate::http::try_box_with((), |()| crate::validity::Marker::new()).ok();
    // A snapshot published since the last observation: the wait below took its wake, or it
    // came during the turn (`try_take`). The first turn takes whatever is published.
    let mut fresh = true;
    // An upload request the wait below took: served at the top, after the latest snapshot is
    // observed and the configuration `Op`s due are written (safety review of the glue, item 5).
    let mut request: Option<ToConfig> = None;
    loop {
        if SNAPSHOT_TO_CONFIG.try_take().is_some() || fresh {
            #[cfg(feature = "test-hooks")]
            crate::hooks::before_observation().await;
            observe();
        }
        if SLOTS.erase_ordered() {
            with_config(|c| c.factory_reset(now_ms()));
            // The session stops for good when the reset begins (`m2-mqtt-client` D7).
            crate::mqtt::factory_reset_began();
        }
        if write_due(&mut map, &mut history, certificate).await {
            // Module doc, step 3. A `request` taken stays for later.
            fresh = false;
            continue;
        }
        let (complete, deadline) =
            with_config(|c| (c.reset_complete(), c.next_deadline_ms())).unwrap_or((false, None));
        if complete && !restart_requested {
            restart_requested = true;
            info!("config: factory reset complete, restart requested");
            crate::restart::request();
        }
        // The broker certificate, for an encrypted connection that opens (`m6-mqtt-tls` D3).
        if crate::broker_certificate::answer(map.as_mut(), certificate) {
            fresh = false;
            continue;
        }
        // The one flash call of a language pack, before the update's (`m6-language-packs` D7).
        if packs.turn(map.as_mut()).await {
            fresh = false;
            continue;
        }
        if let Some(request) = request.take() {
            updater.take(request, &mut map).await;
            fresh = false;
            continue;
        }
        // Step 5: one flash call of the update, then back to the top, so the latest snapshot is
        // observed and every configuration `Op` due runs before its next call (design D6; an Off
        // made during a call is stored before the next one).
        let update_wake = match updater.next(now_ms()) {
            Next::Call => {
                updater.call(&mut map).await;
                fresh = false;
                continue;
            }
            Next::Idle(wake) => wake,
        };
        if let Some(image) = image.as_mut() {
            image.poll(&mut map).await;
        }
        // The snapshot wake (every publish, ≤ 500 ms) bounds this wait even without a deadline.
        let deadline = match (deadline, update_wake) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let deadline = deadline.map_or(Instant::MAX, Instant::from_millis);
        // A hung core 1 publishes nothing, so the validity sample brings its own wake.
        let deadline = image
            .as_ref()
            .and_then(|image| image.deadline())
            .map_or(deadline, |d| d.min(deadline));
        // Test images: also wake for the flash-churn hook (task 5.2).
        #[cfg(feature = "test-hooks")]
        let deadline = crate::hooks::churn_deadline().map_or(deadline, |c| c.min(deadline));
        let woken = select4(
            SNAPSHOT_TO_CONFIG.wait(),
            CONFIG_WAKE.wait(),
            Timer::at(deadline),
            updater.mailbox().request(),
        )
        .await;
        fresh = matches!(woken, Either4::First(()));
        if let Either4::Fourth(taken) = woken {
            request = Some(taken);
        }
        #[cfg(feature = "test-hooks")]
        crate::hooks::churn_if_due(&mut map).await;
    }
}
