//! Wi-Fi station skeleton (task 1.1). The real task (stored credentials, WPA2 provisioning AP,
//! backoff and fallback, design D10) arrives with tasks 2.4 and 4.1; no credential is ever a
//! build-time secret.
//!
//! Until then only the esp32s3 `test` image (the L2 image, never flashed on a board) joins a
//! network, and only esp-emu's public fixture access point (`myssid` / `mypassword`,
//! tests/l2/README.md), so the radio, the station and the DHCP lease are exercised at L2
//! (task 1.3). Every other image, bench esp32 `test` images included, starts the radio without
//! credentials: a WPA2 network with public credentials is one anyone near the bench could host.

use embassy_time::{Duration, Timer};
use esp_radio::wifi::{AuthenticationMethodConfig, Config, WifiController, sta::StationConfig};
use log::{info, warn};

/// esp-emu's soft access point; replaced by the `system` record fixture of task 2.5.
#[cfg(all(feature = "test-hooks", feature = "esp32s3"))]
const L2_STATION: Option<(&str, &str)> = Some(("myssid", "mypassword"));
#[cfg(not(all(feature = "test-hooks", feature = "esp32s3")))]
const L2_STATION: Option<(&str, &str)> = None;

fn station_config() -> StationConfig {
    let Some((ssid, psk)) = L2_STATION else {
        return StationConfig::default();
    };
    StationConfig::default()
        .with_ssid(ssid.try_into().unwrap_or_default())
        .with_authentication(AuthenticationMethodConfig::Wpa2Personal(
            psk.try_into().unwrap_or_default(),
        ))
}

#[embassy_executor::task]
pub async fn wifi_task(mut controller: WifiController<'static>) -> ! {
    if let Err(e) = controller.set_config(&Config::Station(station_config())) {
        warn!("wifi: set_config(STA) failed: {:?}", e);
    }
    if L2_STATION.is_none() {
        info!("wifi: no credentials yet (provisioning arrives with task 4.1)");
    }
    let mut backoff_s = 1u64;
    loop {
        if L2_STATION.is_some() {
            match controller.connect_async().await {
                Ok(info) => {
                    info!("wifi: STA connected: {:?}", info);
                    backoff_s = 1;
                    let reason = controller.wait_for_disconnect_async().await;
                    warn!("wifi: STA disconnected: {:?}", reason);
                }
                Err(e) => warn!(
                    "wifi: STA connect failed: {:?} (retry in {} s)",
                    e, backoff_s
                ),
            }
        }
        Timer::after(Duration::from_secs(backoff_s)).await;
        backoff_s = (backoff_s * 2).min(10);
    }
}
