//! The installer path on core 0 (change `m1-firmware-integration`, task 5.5, design D5 "Installer
//! PUT limits" and "System PUT", D3): `GET`/`PUT /api/v1/installer/limits`, `GET`/`PUT
//! /api/v1/installer/system`, `installer/voltage`, `installer/host-names`, `installer/led`,
//! `installer/display-text` and `installer/wake` (one record, `m3-settings-by-subject` D9,
//! `m4-status-led` D6, `m4-controller-display` D9, D10), `PUT /api/v1/installer/ap-password` (task
//! 5.11), the installer energy routes
//! (`m2-phases-energy-meter` tasks 5.3, 5.4, answered by `energy_path`), `GET`/`PUT
//! /api/v1/installer/mqtt` (`m2-mqtt-client` task 5.1: the PUT lock and `CONFIG_WAKE` of the system
//! PUT, the answer is `mqtt::RESULT`) and `installer/measurements`, the other part of the same
//! record through the same sequence (`m2-measurements-page` task 2.3), as is `installer/vehicle`, a
//! record that shares their job (`m3-vehicle-data` task 4.1), `GET`/`PUT
//! /api/v1/installer/shedding` (`m2-load-shedding` task 4.4: the same, answered by
//! `SHEDDING_RESULT`; the `config` task hands the stored settings to core 1), `GET`/`PUT
//! /api/v1/installer/solar` (`m2-solar-divert`: the shedding flow, answered by `SOLAR_RESULT`),
//! `PUT`/`DELETE /api/v1/installer/mqtt/certificate` (`m6-mqtt-tls`: the flow of the MQTT settings),
//! `POST /api/v1/installer/wifi-scan` (`m1-web-ui` task 3.2, answered by `scan.rs`: it holds no
//! lock and never waits on the radio), the controller's own settings and its restart (answered by
//! `controller_path`), the access by badge (`installer/rfid`, `m4-rfid`: the access check and the
//! PUT lock here, the rest in `rfid_path`), whether an input token is stored (its change is in
//! `token_path`, under the PUT lock), and the `installer_submit` task.
//!
//! Access (`m3-settings-by-subject` D1, D2): [`answer`] checks the access that the route table gave
//! the call, once, before anything else: an open page of the route, else 409 or a live session or
//! 401. What passed goes on, also when its page is closed while it runs (D6).
//!
//! Limits PUT: access control (`InstallerAuth::authorize`: 409, 401) before the body, then the PUT
//! lock, taken with `try_lock`: a PUT that finds it held is 503 `busy` at once, never queued (a
//! handler waiting for the lock does not read its socket, so a stuck write plus client retries
//! would park every connection task; safety review of 5.5). Under it the config lock, then the
//! `APPLIER` lock, for `Applier::stage` (that is the one nesting, in the order config → applier),
//! released at once; `CONFIG_WAKE` so the `config` task writes now; the PUT lock is held until the
//! verdict (the `config` task hands every completion to `Applier::completed`, and the manager ends
//! every staged job with exactly one, so there is no timeout), then released, and the handler
//! polls `Applier::poll_put` until it is done, which `APPLY_TIMEOUT_MS` after the verdict at the
//! latest (504 `stored_apply_pending`). The value never travels to core 1 with the request: the
//! `installer_submit` task rings the depth-1 `DOORBELL` and core 1 applies whatever `APPLIER`
//! accepted last, so a superseded value cannot land late.
//!
//! System PUT, of `installer/system`, `installer/voltage`, `installer/host-names`,
//! `installer/led`, `installer/display-text` and `installer/wake` share the same PUT lock (`try_lock`,
//! 503 `busy` when held), `SYSTEM_RESULT` is reset, `installer::stage_system`, then the next system
//! completion is the answer (the manager refuses a second system job until the first ends, so it
//! cannot be another PUT's). The part that the route holds is merged into the stored record at
//! staging time. LED, display text and wake settings apply once stored and return their document.
//! Other settings apply at the next restart.
//!
//! Wi-Fi join store (change `m1-setup-network`, design D5 step 5, task 3.4): the `wifi` task takes
//! the same PUT lock ([`lock_for_join`], bounded by the join's 5 s window: the one waiter that
//! queues on it, never a handler) and holds it from the staging through the verdict wait, so a
//! system PUT cannot reset `SYSTEM_RESULT` in between (a spurious lost verdict would restart the
//! unit). Under it, [`stage_join`] resets `SYSTEM_RESULT` and stages the Wi-Fi-only update in one
//! synchronous block (safety review 0.9 S3): a completion is delivered by the `config` task on this
//! same executor, so none can land between the two, and a manager `Busy` (a dropped PUT's job still
//! in flight) stages nothing, so its verdict, when it comes, is reset before the next attempt.
//!
//! AP password PUT (task 5.11, design D8): the same flow as the system PUT, with
//! `installer::stage_ap_password` and `AP_PASSWORD_RESULT`; the 200 comes once the `provisioning`
//! record is stored, and it applies at the next restart. The password is moved into the manager
//! before the wait and never logged.
//!
//! Locks: the PUT lock is the one lock held across `.await`s (design D3), by one handler at most,
//! so a write that never gets its verdict holds one connection task, not all of them. Every
//! blocking lock is a short sans-IO hold, never across an `.await`, never around flash. The
//! `INSTALLER_AUTH` lock is taken alone, before the others.
//!
//! Cancellation: a handler dropped at any point (client gone) releases the PUT lock with its guard;
//! the staged write lives in the manager and the applier, so it still ends, its verdict is still
//! adopted and the charger still gets the accepted value. Reboot: nothing here survives one; the
//! `Charger` and the applier restart from the stored maximum (`control::build`).

use api::auth::{Access, Authorized};
use api::error::ApiError;
use api::input_token::render_status;
use api::installer::{
    self, LimitsView, PutPoll, RESUBMIT_MS, render_display_text, render_host_names, render_led,
    render_limits, render_put_limits, render_put_shedding, render_put_solar,
    render_restart_required, render_shedding, render_solar, render_system, render_voltage,
    render_wake,
};
use api::mqtt::resource::{
    MqttView, VehicleResource, check_certificate, render_certificate, render_put_measurements,
    render_put_mqtt, render_put_vehicle, stage_certificate, stage_measurements, stage_mqtt,
    stage_vehicle,
};
use api::render::{BufferFull, Reply, STATE_BUF};
use api::route::InstallerCall;
use config::wifi::StageTry;
use config::{Installer, SystemConfig};
use embassy_futures::select::select;
use embassy_sync::mutex::{Mutex, MutexGuard};
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer, with_timeout};

use crate::config_task::{
    AP_PASSWORD_RESULT, CONFIG_WAKE, INSTALLER_AUTH, SHEDDING_RESULT, SOLAR_RESULT, SYSTEM_RESULT,
    read_config, with_config,
};
use crate::controller_path;
use crate::energy_path;
use crate::mqtt;
use crate::ota::HEAP_RESERVE_BYTES;
use crate::raw_lock::CriticalSectionRawMutex;
use crate::restart;
use crate::revision;
use crate::rfid_path;
use crate::scan;
use crate::shared::{APPLIER, CORE1_WAKE, DOORBELL, MQTT_READINGS, SLOTS, SUBMIT_WAKE};
use crate::storage;

/// Serialises installer and system writes from staging to verdict (design D3, D5). Only ever
/// `try_lock`ed: contention is 503 `busy`, so no handler queues on it. A
/// critical-section raw mutex, not `NoopRawMutex`, only because a static needs a `Sync` lock (the
/// task 2.4 deviation of D3); it is taken on core 0 only and its critical section covers the
/// lock's own state, never the wait.
static PUT_LOCK: Mutex<CriticalSectionRawMutex, ()> = Mutex::new(());

/// The PUT lock, held by the `wifi` task from a join's staging to its verdict.
pub type PutGuard = MutexGuard<'static, CriticalSectionRawMutex, ()>;

/// The PUT lock for a join's store, waited for at most `window_ms` (module doc).
pub async fn lock_for_join(window_ms: u64) -> Option<PutGuard> {
    with_timeout(Duration::from_millis(window_ms), PUT_LOCK.lock())
        .await
        .ok()
}

/// Reset the system verdict and stage the join's Wi-Fi pair, with no `.await` between them (module
/// doc), under the PUT lock (`_held`). The `SystemUpdate` lives only in this call (design D8).
pub fn stage_join(_held: &PutGuard, ssid: &[u8], psk: &config::Secret<63>) -> StageTry {
    // The crates' `String<32>`, inferred from `stage_wifi_join`.
    let Some(ssid) = core::str::from_utf8(ssid)
        .ok()
        .and_then(|s| s.try_into().ok())
    else {
        // Not reachable: the handler's body check made it a valid SSID.
        return StageTry::Refused;
    };
    SYSTEM_RESULT.reset();
    let staged = with_config(|c| {
        // A factory reset refuses the staging for good (design D5 step 5: `not_saved` at once);
        // `stage_wifi_join` reports it as `Busy`, like a system job still in flight.
        if SLOTS.is_latched() || c.is_resetting() {
            return StageTry::Refused;
        }
        match installer::stage_wifi_join(c, &SLOTS, ssid, psk.clone()) {
            Ok(()) => StageTry::Staged,
            // A dropped PUT's system job still in flight: retried within the window (F43).
            Err(ApiError::Busy) => StageTry::Busy,
            Err(_) => StageTry::Refused,
        }
    })
    .unwrap_or(StageTry::Refused);
    if staged == StageTry::Staged {
        CONFIG_WAKE.signal(());
    }
    staged
}

/// How often a waiting handler looks at its verdict and its apply. Every completion is delivered
/// in the `config` task and every apply happens on core 1, neither of which knows the handler, so
/// a poll is the simplest bounded wait; 10 ms is well below a flash write or a control turn.
const POLL: Duration = Duration::from_millis(10);

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// `access`, as it came with the call (`InstallerAuth::authorize`: an open page of it, else 409
/// `pin_not_set` or `recovery_required`, else a live session or 401); 503 before the manager is
/// installed.
fn authorize(access: Access, authorization: Option<&[u8]>) -> Result<Authorized, ApiError> {
    let now = now_ms();
    INSTALLER_AUTH
        .lock(|a| {
            a.borrow_mut()
                .as_mut()
                .map(|auth| auth.authorize(access, authorization, now))
        })
        .unwrap_or(Err(ApiError::Busy))
}

/// Answer one installer resource, `access` being that of its route. Access control comes before the
/// body (api route precedence: 409, 401, then 400 and 422). `arrived_ms`: when the request arrived.
pub async fn answer(
    call: InstallerCall<'_>,
    access: Access,
    authorization: Option<&[u8]>,
    arrived_ms: u64,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    let authorized = authorize(access, authorization)?;
    let rendered = match call {
        InstallerCall::GetLimits(gated) => {
            gated.open(&authorized)?;
            let view = view()?;
            // Fed with the document the client is about to read (design D17).
            revision::observe_limits(&view);
            render_limits(view, buf)
        }
        InstallerCall::PutLimits(gated) => {
            let result = put_limits(gated.open(&authorized)?).await;
            render_put_limits(result, buf)
        }
        // The documents of the system record.
        InstallerCall::GetSystem(gated) => {
            gated.open(&authorized)?;
            render_system(&system_now()?, buf)
        }
        InstallerCall::GetVoltage(gated) => {
            gated.open(&authorized)?;
            render_voltage(&system_now()?, buf)
        }
        InstallerCall::GetHostNames(gated) => {
            gated.open(&authorized)?;
            render_host_names(&system_now()?, buf)
        }
        InstallerCall::GetLed(gated) => {
            gated.open(&authorized)?;
            render_led(&system_now()?, buf)
        }
        InstallerCall::GetDisplayText(gated) => {
            gated.open(&authorized)?;
            render_display_text(&system_now()?, buf)
        }
        InstallerCall::GetWake(gated) => {
            gated.open(&authorized)?;
            render_wake(&system_now()?, buf)
        }
        InstallerCall::PutSystem(gated) => {
            // The lock first: the parsed document (about 500 B) is then never held across an
            // `.await`, so it does not grow the nine connection futures (design D14). Held: 503.
            let _serialised = PUT_LOCK.try_lock().map_err(|_| ApiError::Busy)?;
            let update = gated.open(&authorized)?;
            SYSTEM_RESULT.reset();
            let document = with_config(|c| installer::stage_system(c, &SLOTS, update))
                .unwrap_or(Err(ApiError::Busy))?;
            CONFIG_WAKE.signal(());
            SYSTEM_RESULT.wait().await?;
            match document {
                Some(render) => render(&system_now()?, buf),
                None => render_restart_required(Ok(()), buf),
            }
        }
        InstallerCall::PutApPassword(gated) => {
            let _serialised = PUT_LOCK.try_lock().map_err(|_| ApiError::Busy)?;
            let ap_psk = gated.open(&authorized)?;
            AP_PASSWORD_RESULT.reset();
            with_config(|c| installer::stage_ap_password(c, &SLOTS, ap_psk))
                .unwrap_or(Err(ApiError::Busy))?;
            CONFIG_WAKE.signal(());
            render_restart_required(AP_PASSWORD_RESULT.wait().await, buf)
        }
        // The MQTT resource (`m2-mqtt-client` D7, task 5.4) and the measurements resource
        // (`m2-measurements-page` D3): the two parts of one record, the system PUT's lock and flow.
        // Applying is the `config` task's (`mqtt::completed`, on the completion, before it signals
        // the verdict), so a handler dropped here still leaves the store applied.
        InstallerCall::GetMqtt(gated) => {
            gated.open(&authorized)?;
            return render_mqtt_now(render_put_mqtt, Ok(()), buf);
        }
        InstallerCall::PutMqtt(gated) => {
            let _serialised = begin_put(&mqtt::RESULT, buf, || {
                let update = gated.open(&authorized)?;
                with_config(|c| stage_mqtt(c, &SLOTS, update, storage::device_id()))
                    .unwrap_or(Err(ApiError::Busy))
            })?;
            let result = mqtt::RESULT.wait().await;
            return render_mqtt_now(render_put_mqtt, result, buf);
        }
        // The broker certificate (`m6-mqtt-tls` D3): a job of the MQTT settings' slot, with their
        // flow.
        InstallerCall::PutCertificate(gated) => {
            let _serialised = begin_certificate(Some(gated.open(&authorized)?))?;
            return render_certificate_now(mqtt::RESULT.wait().await, buf);
        }
        InstallerCall::DeleteCertificate(gated) => {
            gated.open(&authorized)?;
            let _serialised = begin_certificate(None)?;
            return render_certificate_now(mqtt::RESULT.wait().await, buf);
        }
        InstallerCall::GetMeasurements(gated) => {
            gated.open(&authorized)?;
            return render_mqtt_now(render_put_measurements, Ok(()), buf);
        }
        InstallerCall::PutMeasurements(gated) => {
            let _serialised = begin_put(&mqtt::RESULT, buf, || {
                let update = gated.open(&authorized)?;
                with_config(|c| stage_measurements(c, &SLOTS, update))
                    .unwrap_or(Err(ApiError::Busy))
            })?;
            let result = mqtt::RESULT.wait().await;
            return render_mqtt_now(render_put_measurements, result, buf);
        }
        // The topics of the car (`m3-vehicle-data` D6), as the two resources above.
        InstallerCall::GetVehicle(gated) => {
            gated.open(&authorized)?;
            return render_vehicle_now(Ok(()), buf);
        }
        InstallerCall::PutVehicle(gated) => {
            let _serialised = begin_put(&mqtt::RESULT, buf, || {
                let update = gated.open(&authorized)?;
                with_config(|c| stage_vehicle(c, &SLOTS, update)).unwrap_or(Err(ApiError::Busy))
            })?;
            let result = mqtt::RESULT.wait().await;
            return render_vehicle_now(result, buf);
        }
        InstallerCall::GetInputToken(gated) => {
            gated.open(&authorized)?;
            let stored = read_config(|c| c.input_token_configured()).ok_or(ApiError::Busy)?;
            render_status(stored, buf)
        }
        // Load shedding (`m2-load-shedding` D8, D10): the system PUT's lock and flow.
        InstallerCall::GetShedding(gated) => {
            gated.open(&authorized)?;
            let settings = with_config(|c| c.shedding()).ok_or(ApiError::Busy)?;
            // Fed with the document the client is about to read (design D17).
            revision::observe_shedding(&settings);
            render_shedding(&settings, buf)
        }
        InstallerCall::PutShedding(gated) => {
            let _serialised = PUT_LOCK.try_lock().map_err(|_| ApiError::Busy)?;
            let update = gated.open(&authorized)?;
            SHEDDING_RESULT.reset();
            with_config(|c| installer::stage_shedding(c, &SLOTS, update))
                .unwrap_or(Err(ApiError::Busy))?;
            CONFIG_WAKE.signal(());
            let result = SHEDDING_RESULT.wait().await;
            // The settings in force, read after the verdict. The document fits `ERROR_BUF`.
            let settings = with_config(|c| c.shedding()).ok_or(ApiError::Busy)?;
            render_put_shedding(result, &settings, buf)
        }
        // Solar charging (`m2-solar-divert` D7, D10): the shedding PUT's flow. The document holds
        // the refresh delay that the two share; it fits `ERROR_BUF`.
        InstallerCall::GetSolar(gated) => {
            gated.open(&authorized)?;
            let (settings, delay_s) = solar_now()?;
            revision::observe_solar(&settings, delay_s);
            render_solar(&settings, delay_s, buf)
        }
        InstallerCall::PutSolar(gated) => {
            let _serialised = PUT_LOCK.try_lock().map_err(|_| ApiError::Busy)?;
            let update = gated.open(&authorized)?;
            SOLAR_RESULT.reset();
            with_config(|c| installer::stage_solar(c, &SLOTS, update))
                .unwrap_or(Err(ApiError::Busy))?;
            CONFIG_WAKE.signal(());
            let result = SOLAR_RESULT.wait().await;
            let (settings, delay_s) = solar_now()?;
            render_put_solar(result, &settings, delay_s, buf)
        }
        // The scan (`m1-web-ui` D10, task 3.2): the access check and the body check as for every
        // installer route, then the hand-off to the `wifi` task, which answers `busy` at once or
        // within 6 s. The reply is rendered into `buf` by `scan::handle`.
        InstallerCall::WifiScan(gated) => {
            gated.open(&authorized)?;
            return scan::handle(buf).await;
        }
        // The meter routes (`m2-phases-energy-meter` tasks 5.3, 5.4): `energy_path` renders them.
        InstallerCall::GetEnergy(gated) => {
            gated.open(&authorized)?;
            return energy_path::get(buf).await;
        }
        InstallerCall::ImportEnergy(gated) => {
            return energy_path::import(gated.open(&authorized)?, buf).await;
        }
        InstallerCall::ResetEnergy(gated) => {
            gated.open(&authorized)?;
            return energy_path::reset(buf).await;
        }
        // The access by badge (`m4-rfid` D6): `rfid_path` renders it. A change has the flow of the
        // MQTT resources.
        InstallerCall::GetRfid(gated) => {
            gated.open(&authorized)?;
            return rfid_path::document(Ok(()), buf);
        }
        InstallerCall::PutRfid(gated) => {
            let _serialised = begin_put(&rfid_path::RESULT, buf, || {
                let update = gated.open(&authorized)?;
                rfid_path::set_flags(update.required, update.remote_start)
            })?;
            let result = rfid_path::RESULT.wait().await;
            return rfid_path::document(result, buf);
        }
        InstallerCall::RemoveBadge(gated) => {
            let _serialised = begin_put(&rfid_path::RESULT, buf, || {
                rfid_path::remove(&gated.open(&authorized)?.name)
            })?;
            let result = rfid_path::RESULT.wait().await;
            return rfid_path::document(result, buf);
        }
        // The addition: its store is the reader task's to start, so nothing is waited for here.
        InstallerCall::ScanBadge(gated) => {
            let badge = gated.open(&authorized)?;
            // Before the wait starts: its answer must fit.
            if buf.len() < STATE_BUF {
                return Err(ApiError::Busy);
            }
            rfid_path::start_scan(&badge.name)?;
            return rfid_path::document(Ok(()), buf);
        }
        InstallerCall::CancelScan(gated) => {
            gated.open(&authorized)?;
            rfid_path::cancel_scan();
            return rfid_path::document(Ok(()), buf);
        }
        // The controller's own settings and its restart: `controller_path` renders them.
        InstallerCall::GetController(gated) => {
            return controller_path::show(gated.open(&authorized)?, buf);
        }
        InstallerCall::ChangeController(gated) => {
            let command = gated.open(&authorized)?;
            return controller_path::change(command, authorization, arrived_ms, buf).await;
        }
    };
    // `STATE_BUF` holds every installer document. A long one does not fit `ERROR_BUF`, the buffer
    // left when the heap has no room for the large one.
    rendered.map_err(|_| ApiError::Busy)
}

/// A copy of the stored system record, so that its documents are rendered outside the config lock
/// (design D3), with its revision observed: the client is about to read it.
fn system_now() -> Result<SystemConfig, ApiError> {
    let system = with_config(|c| c.system().clone()).ok_or(ApiError::Busy)?;
    revision::observe_system();
    Ok(system)
}

/// The solar settings in force and the refresh delay, of one moment.
fn solar_now() -> Result<(evse_core::solar::Settings, u16), ApiError> {
    read_config(|c| (c.solar(), c.shedding().refresh_delay_s)).ok_or(ApiError::Busy)
}

/// A PUT of either part of the MQTT record, of the vehicle record or a change of the access by
/// badge, up to the wait for its verdict in `verdict` (`mqtt::RESULT`, `rfid_path::RESULT`). The
/// returned guard is held until that verdict: with it, and with the manager refusing a second job
/// of the record while one is staged, a PUT only ever reads its own. A function of its own so the
/// parsed settings (about 500 B) are never held in the handler's future across its `.await`.
#[inline(never)]
fn begin_put(
    verdict: &Signal<CriticalSectionRawMutex, Result<(), ApiError>>,
    buf: &[u8],
    stage: impl FnOnce() -> Result<(), ApiError>,
) -> Result<PutGuard, ApiError> {
    // Before anything is staged: with only the small error buffer (the heap refused the big one,
    // `http.rs`) the verdict could not be rendered after the store, which would answer 503 for a
    // PUT that was applied.
    if buf.len() < STATE_BUF {
        return Err(ApiError::Busy);
    }
    stage_put(verdict, stage)
}

/// [`begin_put`] for an answer that fits any reply buffer.
pub(crate) fn stage_put(
    verdict: &Signal<CriticalSectionRawMutex, Result<(), ApiError>>,
    stage: impl FnOnce() -> Result<(), ApiError>,
) -> Result<PutGuard, ApiError> {
    let serialised = PUT_LOCK.try_lock().map_err(|_| ApiError::Busy)?;
    verdict.reset();
    stage()?;
    CONFIG_WAKE.signal(());
    Ok(serialised)
}

/// Stages the broker certificate, or its removal with `None`, up to the wait for its verdict in
/// `mqtt::RESULT`; the guard as for [`begin_put`]. The key is checked first, with no lock held. The
/// request then needs its `der` no more: the manager has copies of its own. No `.await`: what is
/// checked here still holds when the job is staged.
#[inline(never)]
fn begin_certificate(der: Option<&[u8]>) -> Result<PutGuard, ApiError> {
    // The end of the restart's wait could cut the erase: the former certificate lost for nothing.
    if restart::requested() {
        return Err(ApiError::Busy);
    }
    // The sector is outside the map, so the store would not fail by itself.
    if storage::read_only() {
        return Err(ApiError::StorageError);
    }
    let certificate = der.map(check_certificate).transpose()?;
    stage_put(&mqtt::RESULT, || {
        // Beside the two copies of the manager, an Off stored meanwhile keeps its read cache, as
        // during an update. A removal takes none.
        if let Some(der) = der {
            let copies = 2 * (der.len() + CERTIFICATE_EXTRA);
            if crate::heap::free().saturating_sub(copies) < HEAP_RESERVE_BYTES {
                return Err(ApiError::Busy);
            }
        }
        with_config(|c| stage_certificate(c, &SLOTS, certificate)).unwrap_or(Err(ApiError::Busy))
    })
}

/// What `config::StagedCertificate` adds to the certificate: length, checksum, padding.
const CERTIFICATE_EXTRA: usize = 12;

fn render_certificate_now(result: Result<(), ApiError>, buf: &mut [u8]) -> Result<Reply, ApiError> {
    let set = read_config(|c| c.certificate_set()).ok_or(ApiError::Busy)?;
    render_certificate(result, set, buf).map_err(|_| ApiError::Busy)
}

/// `render_put_mqtt` or `render_put_measurements`.
type RenderPut = fn(Result<(), ApiError>, &MqttView<'_>, &mut [u8]) -> Result<Reply, BufferFull>;

/// One of the two documents of the MQTT record as stored now, with the live status or readings:
/// the answer of a PUT, and of a GET with `Ok(())`. Rendered outside the config lock, from a copy
/// (design D3). No `.await`, and a function of its own, so the copy is not in the handler's future.
#[inline(never)]
fn render_mqtt_now(
    render: RenderPut,
    result: Result<(), ApiError>,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    let settings = with_config(|c| c.mqtt().clone()).ok_or(ApiError::Busy)?;
    let view = MqttView {
        settings: &settings,
        session: mqtt::status(),
        cells: &MQTT_READINGS,
        now_ms: now_ms(),
        certificate_set: with_config(|c| c.certificate_set()).ok_or(ApiError::Busy)?,
    };
    // `STATE_BUF` bytes hold the widest document (`installer_mqtt`, `installer_measurements` and
    // `installer_vehicle` tests); only a smaller buffer fails.
    render(result, &view, buf).map_err(|_| ApiError::Busy)
}

/// [`render_mqtt_now`] for the vehicle record.
#[inline(never)]
fn render_vehicle_now(result: Result<(), ApiError>, buf: &mut [u8]) -> Result<Reply, ApiError> {
    let settings = with_config(|c| c.vehicle().clone()).ok_or(ApiError::Busy)?;
    let view = VehicleResource {
        settings: &settings,
        session: mqtt::status(),
        cells: &MQTT_READINGS,
        now_ms: now_ms(),
    };
    render_put_vehicle(result, &view, buf).map_err(|_| ApiError::Busy)
}

/// `GET installer/limits`: the applier's view, `saved` and `phases_defaulted` from the manager
/// (lock order config → applier).
fn view() -> Result<LimitsView, ApiError> {
    with_config(|c| APPLIER.lock(|a| a.borrow().view(c))).ok_or(ApiError::Busy)
}

/// `PUT installer/limits` with a validated value (module doc).
async fn put_limits(installer: Installer) -> Result<LimitsView, ApiError> {
    let ticket = {
        let _serialised = PUT_LOCK.try_lock().map_err(|_| ApiError::Busy)?;
        let ticket =
            with_config(|c| APPLIER.lock(|a| a.borrow_mut().stage(c, &SLOTS, now_ms(), installer)))
                .unwrap_or(Err(ApiError::Busy))?;
        CONFIG_WAKE.signal(());
        while APPLIER.lock(|a| a.borrow().awaiting_verdict(ticket)) {
            Timer::after(POLL).await;
        }
        ticket
    };
    loop {
        // The manager is always loaded here (the PUT was staged with it); lock order config →
        // applier, as `view`.
        let poll = with_config(|c| APPLIER.lock(|a| a.borrow().poll_put(c, ticket, now_ms())))
            .unwrap_or(PutPoll::Done(Err(ApiError::Busy)));
        match poll {
            PutPoll::Done(result) => return result,
            PutPoll::Pending => Timer::after(POLL).await,
        }
    }
}

/// `installer_submit` (core 0, design D5): while the accepted maximum is not applied, ring the
/// doorbell to core 1 (`Applier::poll_submit` decides when, re-ringing after `RESUBMIT_MS` while
/// core 1 has not run), with the applier lock held for `poll_submit` only: core 1 takes the same
/// lock in `Applier::run`. Woken by `SUBMIT_WAKE` (a verdict that leaves an apply pending, from
/// the `config` task; any `Applier::run`, from core 1). Never ends.
#[embassy_executor::task]
pub async fn installer_submit_task() -> ! {
    loop {
        let now = now_ms();
        let (doorbell, pending) = APPLIER.lock(|a| {
            let mut applier = a.borrow_mut();
            (applier.poll_submit(now), applier.apply_pending())
        });
        if let Some(doorbell) = doorbell {
            // Full: a doorbell already waits for core 1 (design D3); a lost one is re-rung.
            let _ = DOORBELL.try_send(doorbell);
            CORE1_WAKE.signal(());
        }
        if pending {
            let _ = select(
                SUBMIT_WAKE.wait(),
                Timer::after(Duration::from_millis(RESUBMIT_MS)),
            )
            .await;
        } else {
            SUBMIT_WAKE.wait().await;
        }
    }
}
