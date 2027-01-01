//! The `wifi` task (change `m1-firmware-integration`, design D10, task 4.1): sole owner of the
//! `WifiController`. The decisions (station backoff, the 60 s access-point fallback, the
//! once-a-minute retry while a setup client is associated, "no SSID: access point and an idle
//! station") are `config::wifi::WifiPolicy`, a host-tested sans-IO machine; this task feeds it
//! radio events and performs its `Action`s.
//!
//! Radio mode (`m1-web-ui` task 3.3, design D10 option A, F-I7): whenever the access point is up
//! the radio runs the access point **and** the station interface; with no stored SSID the station
//! is idle (`StationConfig::default()`, never asked to connect), so a scan can run without
//! switching the mode, which would drop the setup phone. There is no access-point-only mode.
//!
//! Scan (task 3.2, design D10, `scan.rs`): requests reach this task through a depth-1 slot. The
//! task never leaves it unread: `wait()` ends on a request and the scan runs from the main loop,
//! the station attempt and the wait after a refused radio configuration each run beside a loop
//! that answers requests `busy` at once (F36). The gate (`config::wifi::ScanGate`) decides; the
//! scan never stores anything, never changes the mode and never touches the policy's timers.
//!
//! Network view (task 3.1): the station's up flag and its RSSI (read every 10 s while it is
//! connected, F33) and the access point's state and client count are published in atomics for the
//! `info` document.
//!
//! Credentials: the station's SSID and passphrase come from the stored `system` record, the
//! access-point password from `ConfigManager::ap_password_in_force()` (the `provisioning` record
//! as loaded at boot, else the default `openevse`), both read once when the task starts. That
//! accessor is a snapshot taken at `ConfigManager::load`, the same one behind the warning
//! `ap_password_default`, so the AP and the warning cannot disagree, and a password staged later
//! applies at the next restart (spec `network`). No credential is a build-time
//! secret. Secrets are never logged: this file formats no configuration value, only the
//! hostname (the broadcast SSID of the access point), counts and error kinds, and
//! esp-radio's own `Password`/`Secret` `Debug` impls print a fixed redaction anyway. L2 checks
//! the console for the test passwords (`tests/l2/test_network.py`, "Password stays private").
//!
//! Waiting never blocks the control turn: this task lives on core 0, and a connect attempt is
//! bounded by `ATTEMPT_TIMEOUT`.
//!
//! Known blind spot: `WifiController::connect_async` and `set_config` take `&mut`, while the event
//! subscription borrows the controller, so access-point client joins and leaves during a connect
//! attempt (a few seconds, at most once per 60 s while a client is associated) or a radio change
//! are not seen. A missed join only lets the next retry come at the backoff instead of 60 s; a missed
//! leave keeps the slow retry until the next join/leave. Bounded, availability only; the
//! channel-move effect itself is L3 (task 9.2).
//!
//! The scan window is a third such window (`m1-web-ui` task 3.2): `scan_async` takes `&mut` and
//! holds an event subscriber slot, so for its 0.5 to 5 s (at most one per 3 s) the same events are
//! missed, and `ap_clients` can drift by the joins and leaves in that window until the next
//! one is seen (a count too low or too high, capped at `AP_MAX_CLIENTS` by the policy). Nothing safety-related
//! reads it: it shows in `info.network.access_point.clients` and slows the station retries while
//! it is above 0. No direct driver call reads the true count here (no `unsafe`, no new
//! dependency); whether it drifts on silicon is checked at L3 (task 10.7, design D10 residual).
//!
//! Event subscriber slots: esp-radio's event channel has `ESP_RADIO_CONFIG_EVENT_CHANNEL_SUBSCRIBERS`
//! slots (raised from 2 to 4 in `.cargo/esp-config.toml`). `connect_async`, `disconnect_async` and
//! `wait_for_*` take a slot for their duration with `.expect`, so a slot taken for good by another
//! task could make this task panic. This task holds one slot at a time (the `wait` subscription
//! never overlaps a connect attempt), so 3 are left for other tasks that keep a subscription open;
//! raise the setting again beyond that. As of task 5.1 no other task subscribes: the HTTP server,
//! the DHCP server and the stacks read the address and `ap_clients()` instead.
//!
//! The AP's network stack and DHCP server are `net::ap_stack` and `ap_dhcp` (task 5.1); this task
//! only shares the number of associated clients (`ap_clients`).
//!
//! Wi-Fi join (change `m1-setup-network`, design D5, task 3.4): requests reach this task through
//! the depth-1 slot of `join.rs`, taken from the main loop like a scan, and the sequence runs in
//! `join_run.rs` (the host-tested `config::wifi::JoinDriver`). While it runs the task is inside it:
//! no policy attempt, no access-point fallback, no scan (requests answered `busy`), and the gate
//! stays `Joining`. The station's credentials are the task's own: the stored ones at start, the
//! joined ones after a successful join (I8); a failure restores them, never the candidate. A join
//! whose store verdict was lost requests the patient restart and parks the task until it, with the
//! join gate closed. The timed restart after a setup join (D6) is taken from the policy in the main
//! loop, between joins (R9), and dropped once any restart was requested.
//!
//! Access from the board (change `m4-physical-recovery`, design D2): [`request_access`] leaves a
//! request with its time; it ends `wait()`, is taken from the main loop between operations, and
//! the policy opens its window. It is ignored while a restart is pending or `Slots::is_held`; the
//! same hold, said to the policy at each turn, keeps an ended window until it is over. A radio
//! that refuses the access point gets the station back at once.
//!
//! Not here: the station's DHCP hostname (`net.rs`, 4.2), mDNS (`mdns.rs`, 4.3), SNTP (4.4).

mod join_run;

use core::pin::pin;
use core::sync::atomic::{AtomicBool, AtomicI8, AtomicU8, Ordering};

use config::wifi::{
    AP_MAX_CLIENTS, Action, Admission, Radio, SCAN_BOUND_MS, SCAN_DRIVER_MAX_ENTRIES, ScanAnswer,
    ScanEnd, ScanEntry, ScanGate, ScanVerdict, Take, WifiPolicy,
};
use config::{DEFAULT_AP_PSK, Secret, SystemConfig};
use embassy_futures::select::{Either, Either4, select, select4};
use embassy_net::Stack;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use esp_radio::wifi::event::EventInfo;
use esp_radio::wifi::scan::{AccessPointInfo, ScanConfig};
use esp_radio::wifi::{
    AuthenticationMethod, AuthenticationMethodConfig, Config, ConnectionError, Ssid,
    WifiController, WifiError, ap::AccessPointConfig, sta::StationConfig,
};
use log::{info, warn};

use crate::config_task::with_config;
use crate::raw_lock::CriticalSectionRawMutex;
use crate::scan::Port;
use crate::shared::SLOTS;
use crate::{join, restart, storage};
use api::wifi_scan::ScanRecord;

/// A connect attempt that has not ended by itself after this long is abandoned (the driver
/// reports a failure within a few seconds, so this is only a guard against a hang).
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(20);
/// Free heap a scan needs on top of the HTTP floor: the driver's record list of every network in
/// reach (about 120 B each, a crowded band has 50) and the 24 entries copied from it (about 90 B
/// each), at their peak together.
const SCAN_HEAP_MIN_BYTES: usize = crate::http::HEAP_FLOOR_BYTES + 12 * 1024;
/// What a scan's answer has to leave the unit before a request from the board stops the radio.
const SCAN_ANSWER_GRACE: Duration = Duration::from_millis(500);
/// After a refused radio configuration.
const RADIO_RETRY: Duration = Duration::from_secs(5);
/// "channel 6 unless the station dictates" (design D10); the driver follows the station's channel.
const AP_CHANNEL: u8 = 6;

/// The request for the access point from the board's button, with its time: the latest one.
static ACCESS_REQUEST: Signal<CriticalSectionRawMutex, u64> = Signal::new();

/// The board's button asks for the access point at `now_ms`.
pub fn request_access(now_ms: u64) {
    ACCESS_REQUEST.signal(now_ms);
}

/// Stations associated to the access point, written only by the `wifi` task from the events it
/// already receives (task 5.1). Shared through a static rather than a second event subscription:
/// the 4 subscriber slots are the radio crate's, and a task that holds one open for good counts
/// against the 3 spare ones (module doc). Read by the periodic log line now and by the later
/// consumers (the state document's setup hint, the AP-aware retry of the UI) without a lock.
static AP_CLIENTS: AtomicU8 = AtomicU8::new(0);

/// True while the radio is configured with the access point (`ApAndStation`: there is no access-point-only mode, `m1-web-ui` F-I7), written
/// only by the `wifi` task when it applies a radio mode. The HTTP guard accepts the access point's
/// own address as a Host only while this is set: with a station-only radio, 192.168.4.1 may be any
/// host on the LAN's own 192.168.4.0/24 (task 5.1 safety review).
static AP_RUNNING: AtomicBool = AtomicBool::new(false);

/// True while the station is associated and has its network (`WifiPolicy::station_up`), written
/// only by the `wifi` task at the top of its loop and when it loses the station (`m1-web-ui`
/// task 3.1: the `info` document's `network.station`).
static STATION_UP: AtomicBool = AtomicBool::new(false);

/// The station's RSSI in dBm as of the last read, `RSSI_UNKNOWN` before the first read of a
/// connection and while the station is down. Written only by the `wifi` task.
static STATION_RSSI: AtomicI8 = AtomicI8::new(RSSI_UNKNOWN);

/// No RSSI: below the contract's -127 bound (`api::wifi_scan::RSSI_MIN_DBM`), so no reading can
/// be mistaken for it.
const RSSI_UNKNOWN: i8 = i8::MIN;

/// The station's RSSI is read at most this often while it is connected (design D9 A6, F33).
const RSSI_PERIOD: Duration = Duration::from_secs(10);

/// The station's signal in dBm (`-127..=0`) while it is up and has been read, else `None`.
pub fn station_rssi_dbm() -> Option<i8> {
    if !STATION_UP.load(Ordering::Relaxed) {
        return None;
    }
    match STATION_RSSI.load(Ordering::Relaxed) {
        RSSI_UNKNOWN => None,
        dbm => Some(dbm),
    }
}

/// Whether the station is associated and has its network, as of the last turn of the `wifi` task.
pub fn station_up() -> bool {
    STATION_UP.load(Ordering::Relaxed)
}

/// Whether the access point is up as of the last radio mode the `wifi` task applied.
pub fn ap_running() -> bool {
    AP_RUNNING.load(Ordering::Relaxed)
}

/// Set the first time a station connection succeeds, never cleared (the image-validity gate,
/// task 6.3, latches "the network came up").
static STATION_JOINED: AtomicBool = AtomicBool::new(false);

/// A station connection has succeeded in this run.
pub fn station_joined() -> bool {
    STATION_JOINED.load(Ordering::Relaxed)
}

/// The access point is running now, or a station connection has succeeded in this run.
pub fn network_came_up() -> bool {
    AP_RUNNING.load(Ordering::Relaxed) || STATION_JOINED.load(Ordering::Relaxed)
}

/// Associated access-point clients as of the last event the `wifi` task handled.
pub fn ap_clients() -> u8 {
    AP_CLIENTS.load(Ordering::Relaxed)
}

fn publish_ap_clients(policy: &WifiPolicy) {
    // The radio caps the associations at `AP_MAX_CLIENTS`, so this never saturates.
    AP_CLIENTS.store(
        u8::try_from(policy.ap_clients()).unwrap_or(u8::MAX),
        Ordering::Relaxed,
    );
}

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// Publish whether the station is up. A station that is not up has no signal to show.
fn publish_station(policy: &WifiPolicy) {
    let up = policy.station_up();
    STATION_UP.store(up, Ordering::Relaxed);
    if !up {
        STATION_RSSI.store(RSSI_UNKNOWN, Ordering::Relaxed);
    }
}

/// Read the station's RSSI (`WifiController::rssi` takes `&self`, so it needs no `&mut` and can sit
/// between the task's own operations). A failed read keeps the last value; it is retried at the
/// next period, never in a loop.
fn read_rssi(controller: &WifiController<'static>) {
    match controller.rssi() {
        Ok(dbm) => {
            let dbm = dbm.clamp(
                i32::from(api::wifi_scan::RSSI_MIN_DBM),
                i32::from(api::wifi_scan::RSSI_MAX_DBM),
            );
            // Cannot fail: clamped to the i8 range above.
            STATION_RSSI.store(i8::try_from(dbm).unwrap_or(RSSI_UNKNOWN), Ordering::Relaxed);
        }
        Err(e) => warn!("wifi: rssi read failed: {:?}", e),
    }
}

/// What the task needs from the configuration, taken once at start.
struct Credentials {
    /// The station's network: the stored one at start, the joined one after a successful join
    /// (the stored one again, I8). An empty SSID: none, the station is idle (never connects).
    ssid: config::wifi::Ssid,
    psk: Secret<63>,
    /// The hostname, which is the access point's SSID.
    ap_ssid: Ssid,
    ap_psk: Secret<63>,
    /// The state carries the warning `ap_password_default` while this is true.
    ap_password_is_default: bool,
}

impl Credentials {
    fn load() -> Credentials {
        let (system, ap_psk, ap_password_is_default) = with_config(|c| {
            (
                c.system().clone(),
                c.ap_password_in_force(),
                c.ap_password_default_in_force(),
            )
        })
        .unwrap_or_else(|| {
            // Not reachable (`main` installs the manager before spawning this task); if it ever
            // were, a unit that cannot read its configuration is the D4 fail-safe: AP and an idle station,
            // default password.
            warn!("wifi: configuration not installed, fail-safe");
            (
                SystemConfig::fail_safe(storage::device_id()),
                Secret::from_bytes(DEFAULT_AP_PSK.as_bytes()).unwrap_or_default(),
                true,
            )
        });
        Credentials {
            // Cannot fail: both are 32 bytes at most.
            ssid: config::wifi::Ssid::from_slice(system.wifi_ssid.as_bytes()).unwrap_or_default(),
            ap_ssid: system.hostname.as_str().try_into().unwrap_or_default(),
            psk: system.wifi_psk,
            ap_psk,
            ap_password_is_default,
        }
    }

    /// The station for the current network, `None` when there is none.
    fn station(&self) -> Option<StationConfig> {
        station_config(&self.ssid, &self.psk)
    }

    /// `self.station().is_some()`, without building the station (safety review 6.2 L2).
    fn has_station(&self) -> bool {
        has_station_network(&self.ssid)
    }

    /// WPA2-Personal, never open (spec "Provisioning access point is never open"). `None` when
    /// the radio library would refuse the password; the access point is then not started rather
    /// than started open.
    fn access_point(&self) -> Option<AccessPointConfig> {
        let password = self.ap_psk.expose().try_into().ok()?;
        Some(
            AccessPointConfig::default()
                .with_ssid(self.ap_ssid)
                .with_channel(AP_CHANNEL)
                .with_max_connections(AP_MAX_CLIENTS)
                .with_authentication(AuthenticationMethodConfig::Wpa2Personal(password)),
        )
    }
}

/// Whether [`station_config`] gives a station for `ssid`, without building one, which would copy
/// the password onto the stack (safety review 6.2 L2). Only the SSID can make it `None`: empty,
/// or not UTF-8 (at most 32 bytes by its type, the driver's bound); the password cannot, a
/// `Secret<63>` always fits the driver's 64 bytes.
fn has_station_network(ssid: &[u8]) -> bool {
    !ssid.is_empty() && core::str::from_utf8(ssid).is_ok()
}

/// The station for a network; an empty SSID is "none". An empty passphrase is an open network
/// (validated and stored that way by the installer, m1-config, and by the join's body check).
fn station_config(ssid: &[u8], psk: &Secret<63>) -> Option<StationConfig> {
    if !has_station_network(ssid) {
        return None;
    }
    let authentication = if psk.is_set() {
        AuthenticationMethodConfig::Wpa2Personal(psk.expose().try_into().ok()?)
    } else {
        AuthenticationMethodConfig::Open
    };
    Some(
        StationConfig::default()
            .with_ssid(core::str::from_utf8(ssid).ok()?.try_into().ok()?)
            .with_authentication(authentication),
    )
}

/// Put the radio in `radio` with `station` as the station's network (the current one, or a join's
/// candidate: the same mode either way, so no Wi-Fi restart, F9); the errors carry no credential.
fn set_radio(
    controller: &mut WifiController<'static>,
    radio: Radio,
    station: Option<StationConfig>,
    creds: &Credentials,
) -> Result<(), WifiError> {
    let config = match (radio, station, creds.access_point()) {
        (Radio::StationOnly, Some(sta), _) => Config::Station(sta),
        (Radio::ApAndStation, Some(sta), Some(ap)) => Config::AccessPointStation(sta, ap),
        // No stored SSID: the station is idle, the driver's default configuration with an empty
        // SSID (accepted, F19 (2)); the policy never asks it to connect.
        (Radio::ApAndStation, None, Some(ap)) => {
            Config::AccessPointStation(StationConfig::default(), ap)
        }
        _ => return Err(WifiError::InvalidArguments),
    };
    controller.set_config(&config)
}

/// Put the radio in `radio` with the current station network.
fn apply_radio(
    controller: &mut WifiController<'static>,
    radio: Radio,
    creds: &Credentials,
) -> Result<(), WifiError> {
    set_radio(controller, radio, creds.station(), creds)
}

/// Whether the stored network is there: a test image can hide it (`/debug/network-lost`).
fn in_range() -> bool {
    #[cfg(feature = "test-hooks")]
    let lost = crate::hooks::network_lost();
    #[cfg(not(feature = "test-hooks"))]
    let lost = false;
    !lost
}

/// One station connection attempt, bounded by `ATTEMPT_TIMEOUT`. True when associated.
async fn attempt(controller: &mut WifiController<'static>) -> bool {
    info!("wifi: station connecting");
    #[cfg(feature = "test-hooks")]
    if !in_range() {
        // The first attempt after the loss ends the connection, which the radio still has.
        let _ = with_timeout(Duration::from_secs(2), controller.disconnect_async()).await;
        warn!("wifi: station connect failed: out of range");
        return false;
    }
    match with_timeout(ATTEMPT_TIMEOUT, controller.connect_async()).await {
        Ok(Ok(info)) => {
            info!("wifi: station connected, channel {}", info.channel);
            true
        }
        // The reason only: the error also carries the network's SSID and BSSID.
        Ok(Err(ConnectionError::Failed(info))) => {
            warn!("wifi: station connect failed: {:?}", info.reason);
            false
        }
        Ok(Err(e)) => {
            warn!("wifi: station connect failed: {:?}", e);
            false
        }
        Err(_) => {
            warn!("wifi: station connect timed out");
            let _ = with_timeout(Duration::from_secs(2), controller.disconnect_async()).await;
            false
        }
    }
}

/// A request from the board, taken between two operations of the task.
fn open_access(policy: &mut WifiPolicy, asked_ms: u64) {
    if restart::requested() || SLOTS.is_held() {
        info!("wifi: access from the board ignored: an update, a reset or a restart is under way");
    } else if policy.open_ap_window(asked_ms, now_ms()) {
        info!("wifi: access from the board");
    } else {
        info!("wifi: access from the board dropped, it waited too long");
    }
}

/// Wait for the policy's next deadline, feeding it the events that change its inputs: a lost
/// station, an access-point client joining or leaving. Returns when a deadline passed, when the
/// policy needs the radio (a connection lost) or when a scan request arrived (the scan runs from
/// the main loop: the event subscription borrows the controller and `scan_async` needs it `&mut`).
/// A request from the board ends it too: it is returned, for the main loop to apply.
async fn wait(
    controller: &WifiController<'static>,
    policy: &mut WifiPolicy,
    rssi_due_ms: &mut u64,
    gate: &ScanGate,
    scan: Port,
    join: join::Port,
) -> Option<u64> {
    // The subscription borrows the controller, so it lives only here, between the `&mut` uses
    // (attempts and radio changes); events during those are not seen (known blind spot, module doc).
    let Ok(mut events) = controller.subscribe() else {
        warn!("wifi: no event subscription, polling");
        Timer::after(Duration::from_secs(1)).await;
        if policy.station_up() && !controller.is_connected() {
            policy.station_failed(now_ms());
        }
        return None;
    };
    loop {
        // A loss between the attempt's success and the subscription.
        if policy.station_up() && !(controller.is_connected() && in_range()) {
            info!("wifi: station lost");
            policy.station_failed(now_ms());
            return None;
        }
        // The signal of a connected station, at once after it connects and every 10 s after.
        if policy.station_up() && now_ms() >= *rssi_due_ms {
            read_rssi(controller);
            *rssi_due_ms = now_ms().saturating_add(RSSI_PERIOD.as_millis());
        }
        let policy_due = policy.next_deadline_ms();
        let now = now_ms();
        // The scan's spacing and the join's cool-down end (each turns its flag `idle` on).
        let gate_due = gate
            .next_deadline_ms(now)
            .into_iter()
            .chain(gate.join_next_deadline_ms(now))
            .min();
        let rssi_due = policy.station_up().then_some(*rssi_due_ms);
        let deadline = policy_due
            .into_iter()
            .chain(gate_due)
            .chain(rssi_due)
            .min()
            .map_or(Instant::MAX, Instant::from_millis);
        let woke = match select(
            select4(
                Timer::at(deadline),
                events.next_event_pure(),
                scan.requested(),
                join.requested(),
            ),
            ACCESS_REQUEST.wait(),
        )
        .await
        {
            Either::First(woke) => woke,
            Either::Second(asked_ms) => return Some(asked_ms),
        };
        match woke {
            // The policy's and the gate's deadlines end the wait (the gate's turns `idle` on, for
            // the handlers; the policy's include the timed restart); the signal read's does not.
            Either4::First(()) => {
                let now = now_ms();
                if policy_due.is_some_and(|due| now >= due)
                    || gate_due.is_some_and(|due| now >= due)
                {
                    return None;
                }
            }
            Either4::Second(EventInfo::StationDisconnected { reason, .. }) => {
                if policy.station_up() {
                    info!("wifi: station lost, reason {}", reason);
                    policy.station_failed(now_ms());
                    return None;
                }
            }
            Either4::Second(EventInfo::AccessPointStationConnected { .. }) => {
                policy.ap_client_joined();
                publish_ap_clients(policy);
                info!(
                    "wifi: AP client joined ({} associated)",
                    policy.ap_clients()
                );
            }
            Either4::Second(EventInfo::AccessPointStationDisconnected { .. }) => {
                policy.ap_client_left();
                publish_ap_clients(policy);
                info!("wifi: AP client left ({} associated)", policy.ap_clients());
            }
            Either4::Second(_) => {}
            Either4::Third(()) | Either4::Fourth(()) => return None,
        }
    }
}

/// One station attempt, after the cool-down of a timed-out scan if one holds it (the policy's
/// timers are not touched: the attempt was due, it starts late). Requests that arrive meanwhile
/// are answered `busy` from here, never left unread (F36). True when associated.
async fn connect(
    controller: &mut WifiController<'static>,
    gate: &mut ScanGate,
    scan: Port,
    join: join::Port,
) -> bool {
    gate.connect_started();
    scan.publish_idle(false);
    join.publish_idle(false);
    let work = async {
        if let Some(until) = gate.connect_hold_until_ms(now_ms()) {
            info!("wifi: station attempt waits for the scan cool-down");
            Timer::at(Instant::from_millis(until)).await;
        }
        attempt(controller).await
    };
    let associated = scan.refusing_meanwhile(pin!(work)).await;
    gate.connect_ended();
    associated
}

/// Serve the request in the slot: the gate decides, the scan runs here in the mode in force
/// (never changing it), bounded at `SCAN_BOUND_MS`, the future dropped on timeout. Never called
/// while a station attempt or a retry runs: the task is in one place at a time, and the gate
/// refuses anyway.
async fn serve_scan(
    controller: &mut WifiController<'static>,
    gate: &mut ScanGate,
    scan: Port,
    join: join::Port,
    n: u32,
) {
    // The driver allocates the result list and ours is copied from it: with too little heap
    // left the request is refused like an HTTP buffer would be, never an allocation failure
    // (which resets the unit). Checked here, with no await before the scan starts.
    if crate::heap::free() < SCAN_HEAP_MIN_BYTES {
        warn!("wifi: scan refused, low heap");
        // The spacing starts, so the handlers are answered `busy` at once from the published flag.
        gate.heap_refused(now_ms());
        scan.answer(n, ScanAnswer::Busy);
        return;
    }
    let started = now_ms();
    if gate.admit(started) == Admission::Busy {
        scan.answer(n, ScanAnswer::Busy);
        return;
    }
    // No await since the request was taken: another handler cannot have slipped in. A join waits
    // too: the gate refuses it while the scan runs (I16).
    scan.publish_idle(false);
    join.publish_idle(false);
    let config = ScanConfig::default().with_max(SCAN_DRIVER_MAX_ENTRIES);
    let outcome = with_timeout(
        Duration::from_millis(SCAN_BOUND_MS),
        controller.scan_async(&config),
    )
    .await;
    let ended = now_ms();
    let end = match &outcome {
        Ok(Ok(_)) => ScanEnd::Result,
        Ok(Err(_)) => ScanEnd::DriverError,
        Err(_) => ScanEnd::TimedOut,
    };
    let verdict = gate.scan_ended(ended, end);
    // One line per scan: the kind of end and the counts, never a network's name.
    let (what, count) = match (&outcome, verdict) {
        (Ok(Ok(found)), ScanVerdict::Reply) => {
            answer_found(scan, n, found);
            ("ok", found.len())
        }
        (Ok(Ok(found)), ScanVerdict::Failed) => ("too soon", found.len()),
        (Ok(Err(_)), _) => ("driver error", 0),
        (Err(_), _) => ("timed out", 0),
    };
    if what != "ok" {
        scan.answer(n, ScanAnswer::Failed);
    }
    info!(
        "wifi: scan {} in {} ms, {} networks",
        what,
        ended.saturating_sub(started),
        count
    );
}

/// Select the visible, deduplicated, strongest networks of the driver's list once
/// (`api::wifi_scan::select`) and store them in the mailbox. A sync function of its own, so the
/// 12-entry working list lives on the executor's stack for the call, not in the task's future.
#[inline(never)]
fn answer_found(scan: Port, n: u32, found: &[AccessPointInfo]) {
    let networks = api::wifi_scan::select(found.iter().map(|ap| ScanRecord {
        ssid: ap.ssid.as_bytes(),
        rssi_dbm: ap.signal_strength,
        open: ap.auth_method == Some(AuthenticationMethod::None),
    }));
    scan.answer_done(
        n,
        networks
            .iter()
            .filter_map(|net| ScanEntry::new(net.ssid.as_bytes(), net.rssi_dbm, net.open)),
    );
}

/// `sta`: the station's network stack, for a join's address (`None` without one: a join then ends
/// `no_address`).
/// The join request in the slot, taken (or refused) by the gate. None once a restart is requested:
/// the request stays in the slot and its handler withdraws it after 2 s (503 `busy`).
fn take_join(join: join::Port, gate: &mut ScanGate, creds: &Credentials) -> Option<Take> {
    if restart::requested() {
        return None;
    }
    join.take_request(now_ms(), gate, &creds.ssid, &creds.psk)
}

#[embassy_executor::task]
pub async fn wifi_task(mut controller: WifiController<'static>, sta: Option<Stack<'static>>) -> ! {
    let mut creds = Credentials::load();
    info!(
        "wifi: station network stored: {}, AP password is the default: {}",
        creds.has_station(),
        creds.ap_password_is_default
    );
    // Not reachable: `main` boxes the hand-offs before spawning this task.
    let (Some(scan), Some(join)) = (Port::get(), join::Port::get()) else {
        warn!("wifi: no scan or join hand-off, the task does not run");
        loop {
            core::future::pending::<()>().await;
        }
    };
    let mut policy = WifiPolicy::new(now_ms(), creds.has_station());
    let mut gate = ScanGate::new();
    let mut rssi_due_ms = 0;
    // A scan needs a configured radio (the driver refuses one before the first configuration).
    let mut radio_ready = false;
    // A request from the board that ended a `wait`.
    let mut access = None;
    loop {
        // Before the request is applied: the loop may have slept since the hook was set.
        #[cfg(feature = "test-hooks")]
        policy.set_ap_window_ms(crate::hooks::ap_window_ms());
        if let Some(asked_ms) = access.take().or_else(|| ACCESS_REQUEST.try_take()) {
            open_access(&mut policy, asked_ms);
        }
        // The count also drops to 0 when the station connects and the access point stops.
        publish_ap_clients(&policy);
        publish_station(&policy);
        if !policy.station_up() {
            // The next connection reads its signal at once.
            rssi_due_ms = 0;
        }
        // The timed restart after a setup join (D6), only here, between joins (R9): a join running
        // at the deadline delays it until it ends, and so does an update. Any restart already requested
        // makes it moot.
        if restart::requested() {
            policy.restart_requested();
        }
        if let Some(token) = policy.take_restart_due(now_ms(), SLOTS.is_updating()) {
            info!("wifi: setup restart due, the access point stops with it");
            restart::request_unattended(token);
        }
        #[cfg(feature = "test-hooks")]
        policy.set_setup_restart_ms(crate::hooks::join_restart_delay_ms());
        let now = now_ms();
        scan.publish_idle(radio_ready && gate.is_idle(now));
        // No join once a restart is requested: it would be cut half-way.
        join.publish_idle(radio_ready && gate.join_idle(now) && !restart::requested());
        // No await from here to the radio change: the hold read is the one in force then.
        policy.set_held(SLOTS.is_held());
        match policy.poll(now_ms()) {
            Action::ApplyRadio(radio) => match apply_radio(&mut controller, radio, &creds) {
                Ok(()) => {
                    policy.radio_applied();
                    radio_ready = true;
                    AP_RUNNING.store(radio == Radio::ApAndStation, Ordering::Relaxed);
                    match radio {
                        Radio::StationOnly => info!("wifi: station only"),
                        Radio::ApAndStation => info!(
                            "wifi: access point '{}' up (WPA2), station {}",
                            creds.ap_ssid.as_str(),
                            if creds.has_station() {
                                "retries go on"
                            } else {
                                "idle"
                            }
                        ),
                    }
                }
                Err(e) => {
                    warn!("wifi: radio configuration {:?} refused: {:?}", radio, e);
                    // The station's configuration is applied at once.
                    if policy.radio_refused(now_ms()) {
                        warn!("wifi: access from the board dropped");
                        continue;
                    }
                    gate.radio_retry_started();
                    scan.publish_idle(false);
                    join.publish_idle(false);
                    let retry = async {
                        Timer::after(RADIO_RETRY).await;
                        true
                    };
                    scan.refusing_meanwhile(pin!(retry)).await;
                    gate.radio_retry_ended();
                }
            },
            Action::Connect => {
                if connect(&mut controller, &mut gate, scan, join).await {
                    STATION_JOINED.store(true, Ordering::Relaxed);
                    policy.station_connected(now_ms());
                    if policy.radio() == Radio::StationOnly && !policy.station_up() {
                        info!("wifi: access point stops");
                    }
                } else {
                    policy.station_failed(now_ms());
                }
            }
            Action::Wait => {
                if let Some(n) = scan.take_request() {
                    serve_scan(&mut controller, &mut gate, scan, join, n).await;
                    // Its handler has not run yet: the radio change of a request that waited for
                    // the scan would cut the answer.
                    if ACCESS_REQUEST.signaled() {
                        let grace = async {
                            Timer::after(SCAN_ANSWER_GRACE).await;
                            true
                        };
                        scan.refusing_meanwhile(pin!(grace)).await;
                    }
                } else if let Some(take) = take_join(join, &mut gate, &creds) {
                    // A refused take was answered from the slot: nothing runs.
                    if let Take::Run { n, via_station } = take {
                        let run = join_run::Join {
                            controller: &mut controller,
                            policy: &mut policy,
                            gate: &mut gate,
                            creds: &mut creds,
                            port: join,
                            sta,
                        };
                        let work = run.run(n, via_station);
                        if scan.refusing_meanwhile(pin!(work)).await {
                            // The store's verdict was lost: the restart is requested; leave the
                            // radio, the gate and the policy as they are until it.
                            scan.refuse_requests().await;
                        }
                        // A joined station reads its signal at once.
                        rssi_due_ms = 0;
                    }
                } else {
                    access = wait(
                        &controller,
                        &mut policy,
                        &mut rssi_due_ms,
                        &gate,
                        scan,
                        join,
                    )
                    .await;
                }
            }
        }
    }
}
