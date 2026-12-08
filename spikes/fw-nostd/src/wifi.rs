//! Wi-Fi STA with a reconnect loop and an AP provisioning fallback after 60 s without STA.
//! Credentials come from build-time env vars and are never committed.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use embassy_time::{Duration, Instant, Timer};
use esp_radio::wifi::{
    AuthenticationMethodConfig, Config, WifiController, ap::AccessPointConfig, sta::StationConfig,
};
use log::{info, warn};

const SSID: Option<&str> = option_env!("NOVA_WIFI_SSID");
const PSK: Option<&str> = option_env!("NOVA_WIFI_PSK");

/// Open provisioning AP, as upstream's AP mode. SSID is a fixed spike value.
const AP_SSID: &str = "nova-spike-setup";
const AP_FALLBACK_AFTER: Duration = Duration::from_secs(60);

/// True while the AP fallback is up (read by the status endpoint).
pub static AP_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Successful STA associations since boot; re-associations are this minus one (`/status`).
pub static ASSOCIATIONS: AtomicU32 = AtomicU32::new(0);

fn station_config() -> StationConfig {
    // Without build-time credentials the STA never joins and the AP fallback is exercised.
    let ssid = SSID.unwrap_or("nova-no-credentials");
    let psk = PSK.unwrap_or("nova-no-psk");
    let auth = if SSID.is_some() && PSK.map(str::is_empty).unwrap_or(true) {
        AuthenticationMethodConfig::Open
    } else {
        AuthenticationMethodConfig::Wpa2Personal(psk.try_into().unwrap_or_default())
    };
    StationConfig::default()
        .with_ssid(ssid.try_into().unwrap_or_default())
        .with_authentication(auth)
}

fn ap_config() -> AccessPointConfig {
    AccessPointConfig::default()
        .with_ssid(AP_SSID.try_into().unwrap_or_default())
        .with_channel(6)
}

#[embassy_executor::task]
pub async fn wifi_task(mut controller: WifiController<'static>) -> ! {
    let sta = station_config();
    if let Err(e) = controller.set_config(&Config::Station(sta.clone())) {
        warn!("wifi: set_config(STA) failed: {:?}", e);
    }
    info!(
        "wifi: STA mode, ssid configured at build time: {}",
        SSID.is_some()
    );

    let mut sta_lost_since = Instant::now();
    let mut backoff_s = 1u64;
    loop {
        if controller.is_connected() {
            backoff_s = 1;
            // Returns when the AP drops us; then the reconnect loop below takes over.
            let reason = controller.wait_for_disconnect_async().await;
            warn!("wifi: STA disconnected: {:?}", reason);
            sta_lost_since = Instant::now();
            continue;
        }

        if !AP_ACTIVE.load(Ordering::Relaxed) && sta_lost_since.elapsed() >= AP_FALLBACK_AFTER {
            match controller.set_config(&Config::AccessPointStation(sta.clone(), ap_config())) {
                Ok(()) => {
                    AP_ACTIVE.store(true, Ordering::Relaxed);
                    info!("wifi: no STA for 60 s, AP fallback '{}' up", AP_SSID);
                }
                Err(e) => warn!("wifi: AP fallback failed: {:?}", e),
            }
        }

        match controller.connect_async().await {
            Ok(info) => {
                ASSOCIATIONS.fetch_add(1, Ordering::Relaxed);
                info!("wifi: STA connected: {:?}", info);
                if AP_ACTIVE.swap(false, Ordering::Relaxed) {
                    // Provisioning done: drop back to STA only.
                    if let Err(e) = controller.set_config(&Config::Station(sta.clone())) {
                        warn!("wifi: leaving AP mode failed: {:?}", e);
                    }
                    info!("wifi: AP fallback stopped");
                }
                continue;
            }
            Err(e) => warn!(
                "wifi: STA connect failed: {:?} (retry in {} s)",
                e, backoff_s
            ),
        }

        // Do not sleep past the fallback deadline: the AP must come up promptly after 60 s.
        let mut wait = Duration::from_secs(backoff_s);
        if !AP_ACTIVE.load(Ordering::Relaxed) {
            let until_fallback = AP_FALLBACK_AFTER
                .checked_sub(sta_lost_since.elapsed())
                .unwrap_or(Duration::from_millis(0));
            wait = wait.min(until_fallback);
        }
        Timer::after(wait).await;
        backoff_s = (backoff_s * 2).min(10);
    }
}
