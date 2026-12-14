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
//! Not here: the station's DHCP hostname (`net.rs`, 4.2), mDNS (`mdns.rs`, 4.3), SNTP (4.4).

use core::sync::atomic::{AtomicBool, AtomicI8, AtomicU8, Ordering};

use config::wifi::{Action, Radio, WifiPolicy};
use config::{DEFAULT_AP_PSK, Secret, SystemConfig};
use embassy_futures::select::{Either, select};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use esp_radio::wifi::event::EventInfo;
use esp_radio::wifi::{
    AuthenticationMethodConfig, Config, ConnectionError, Ssid, WifiController, WifiError,
    ap::AccessPointConfig, sta::StationConfig,
};
use log::{info, warn};

use crate::config_task::with_config;
use crate::storage;

/// A connect attempt that has not ended by itself after this long is abandoned (the driver
/// reports a failure within a few seconds, so this is only a guard against a hang).
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(20);
/// After a refused radio configuration.
const RADIO_RETRY: Duration = Duration::from_secs(5);
/// "channel 6 unless the station dictates" (design D10); the driver follows the station's channel.
const AP_CHANNEL: u8 = 6;
/// At most this many AP clients: setup is one phone, and a bystander who knows the default
/// password cannot take every slot or grow the driver's per-client heap without bound. It matches
/// the 4 leases of the AP's DHCP server (task 5.1).
const AP_MAX_CLIENTS: u16 = 4;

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

/// Whether the access point is up as of the last radio mode the `wifi` task applied.
pub fn ap_running() -> bool {
    AP_RUNNING.load(Ordering::Relaxed)
}

/// Set the first time a station connection succeeds, never cleared (the image-validity gate,
/// task 6.3, latches "the network came up").
static STATION_JOINED: AtomicBool = AtomicBool::new(false);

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
    /// `None`: no stored SSID, the station is idle (never connects).
    station: Option<StationConfig>,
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
            station: station_config(&system),
            ap_ssid: system.hostname.as_str().try_into().unwrap_or_default(),
            ap_psk,
            ap_password_is_default,
        }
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

/// The station for the stored network; an empty SSID is "none stored". An empty passphrase is an
/// open network (validated and stored that way by the installer, m1-config).
fn station_config(system: &SystemConfig) -> Option<StationConfig> {
    if system.wifi_ssid.is_empty() {
        return None;
    }
    let authentication = if system.wifi_psk.is_set() {
        AuthenticationMethodConfig::Wpa2Personal(system.wifi_psk.expose().try_into().ok()?)
    } else {
        AuthenticationMethodConfig::Open
    };
    Some(
        StationConfig::default()
            .with_ssid(system.wifi_ssid.as_str().try_into().ok()?)
            .with_authentication(authentication),
    )
}

/// Put the radio in `radio`; the errors carry no credential.
fn apply_radio(
    controller: &mut WifiController<'static>,
    radio: Radio,
    creds: &Credentials,
) -> Result<(), WifiError> {
    let config = match (radio, &creds.station, creds.access_point()) {
        (Radio::StationOnly, Some(sta), _) => Config::Station(sta.clone()),
        // No stored SSID: the station is idle, the driver's default configuration with an empty
        // SSID (accepted, F19 (2)); the policy never asks it to connect.
        (Radio::ApAndStation, None, Some(ap)) => {
            Config::AccessPointStation(StationConfig::default(), ap)
        }
        (Radio::ApAndStation, Some(sta), Some(ap)) => Config::AccessPointStation(sta.clone(), ap),
        _ => return Err(WifiError::InvalidArguments),
    };
    controller.set_config(&config)
}

/// One station connection attempt, bounded by `ATTEMPT_TIMEOUT`. True when associated.
async fn attempt(controller: &mut WifiController<'static>) -> bool {
    info!("wifi: station connecting");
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

/// Wait for the policy's next deadline, feeding it the events that change its inputs: a lost
/// station, an access-point client joining or leaving. Returns when a deadline passed or the
/// policy needs the radio (a connection lost).
async fn wait(
    controller: &WifiController<'static>,
    policy: &mut WifiPolicy,
    rssi_due_ms: &mut u64,
) {
    // The subscription borrows the controller, so it lives only here, between the `&mut` uses
    // (attempts and radio changes); events during those are not seen (known blind spot, module doc).
    let Ok(mut events) = controller.subscribe() else {
        warn!("wifi: no event subscription, polling");
        Timer::after(Duration::from_secs(1)).await;
        if policy.station_up() && !controller.is_connected() {
            policy.station_failed(now_ms());
        }
        return;
    };
    loop {
        // A loss between the attempt's success and the subscription.
        if policy.station_up() && !controller.is_connected() {
            info!("wifi: station lost");
            policy.station_failed(now_ms());
            return;
        }
        // The signal of a connected station, at once after it connects and every 10 s after.
        if policy.station_up() && now_ms() >= *rssi_due_ms {
            read_rssi(controller);
            *rssi_due_ms = now_ms().saturating_add(RSSI_PERIOD.as_millis());
        }
        let policy_due = policy.next_deadline_ms();
        let rssi_due = policy.station_up().then_some(*rssi_due_ms);
        let deadline = policy_due
            .into_iter()
            .chain(rssi_due)
            .min()
            .map_or(Instant::MAX, Instant::from_millis);
        match select(Timer::at(deadline), events.next_event_pure()).await {
            // The policy's deadline ends the wait; the signal read's does not.
            Either::First(()) => {
                if policy_due.is_some_and(|due| now_ms() >= due) {
                    return;
                }
            }
            Either::Second(EventInfo::StationDisconnected { reason, .. }) => {
                if policy.station_up() {
                    info!("wifi: station lost, reason {}", reason);
                    policy.station_failed(now_ms());
                    return;
                }
            }
            Either::Second(EventInfo::AccessPointStationConnected { .. }) => {
                policy.ap_client_joined();
                publish_ap_clients(policy);
                info!(
                    "wifi: AP client joined ({} associated)",
                    policy.ap_clients()
                );
            }
            Either::Second(EventInfo::AccessPointStationDisconnected { .. }) => {
                policy.ap_client_left();
                publish_ap_clients(policy);
                info!("wifi: AP client left ({} associated)", policy.ap_clients());
            }
            Either::Second(_) => {}
        }
    }
}

#[embassy_executor::task]
pub async fn wifi_task(mut controller: WifiController<'static>) -> ! {
    let creds = Credentials::load();
    info!(
        "wifi: station network stored: {}, AP password is the default: {}",
        creds.station.is_some(),
        creds.ap_password_is_default
    );
    let mut policy = WifiPolicy::new(now_ms(), creds.station.is_some());
    let mut rssi_due_ms = 0;
    loop {
        // The count also drops to 0 when the station connects and the access point stops.
        publish_ap_clients(&policy);
        publish_station(&policy);
        if !policy.station_up() {
            // The next connection reads its signal at once.
            rssi_due_ms = 0;
        }
        match policy.poll(now_ms()) {
            Action::ApplyRadio(radio) => match apply_radio(&mut controller, radio, &creds) {
                Ok(()) => {
                    policy.radio_applied();
                    AP_RUNNING.store(radio == Radio::ApAndStation, Ordering::Relaxed);
                    match radio {
                        Radio::StationOnly => info!("wifi: station only"),
                        Radio::ApAndStation => info!(
                            "wifi: access point '{}' up (WPA2), station {}",
                            creds.ap_ssid.as_str(),
                            if creds.station.is_some() {
                                "retries go on"
                            } else {
                                "idle"
                            }
                        ),
                    }
                }
                Err(e) => {
                    warn!("wifi: radio configuration {:?} refused: {:?}", radio, e);
                    Timer::after(RADIO_RETRY).await;
                }
            },
            Action::Connect => {
                if attempt(&mut controller).await {
                    STATION_JOINED.store(true, Ordering::Relaxed);
                    policy.station_connected(now_ms());
                    if policy.radio() == Radio::StationOnly && !policy.station_up() {
                        info!("wifi: access point stops");
                    }
                } else {
                    policy.station_failed(now_ms());
                }
            }
            Action::Wait => wait(&controller, &mut policy, &mut rssi_due_ms).await,
        }
    }
}
