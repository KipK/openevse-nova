//! Wi-Fi STA with reconnect and AP provisioning fallback (D6).
use crate::{creds, diag, state};
use anyhow::Result;
use embedded_svc::wifi::{
    AccessPointConfiguration, AuthMethod, ClientConfiguration, Configuration,
};
use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::wifi::EspWifi;
use log::{info, warn};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// D6 pass bar: AP fallback reachable after 60 s without STA.
const AP_FALLBACK_AFTER: Duration = Duration::from_secs(60);
const AP_SSID: &str = "nova-spike";

fn sta_config(ssid: &str, psk: &str) -> ClientConfiguration {
    ClientConfiguration {
        ssid: ssid.try_into().unwrap_or_default(),
        password: psk.try_into().unwrap_or_default(),
        auth_method: if psk.is_empty() {
            AuthMethod::None
        } else {
            AuthMethod::WPA2Personal
        },
        ..Default::default()
    }
}

fn ap_config() -> AccessPointConfiguration {
    AccessPointConfiguration {
        ssid: AP_SSID.try_into().unwrap_or_default(),
        auth_method: AuthMethod::None,
        channel: 1,
        max_connections: 2,
        ..Default::default()
    }
}

pub struct Wifi {
    wifi: EspWifi<'static>,
    sta: Option<(String, String)>,
    boot: Instant,
    last_try: Instant,
    backoff: Duration,
    ap_on: bool,
}

impl Wifi {
    pub fn start(
        modem: Modem<'static>,
        sysloop: EspSystemEventLoop,
        nvs_part: EspDefaultNvsPartition,
        nvs: &creds::SharedNvs,
    ) -> Result<Self> {
        let mut wifi = EspWifi::new(modem, sysloop, Some(nvs_part))?;
        let sta = creds::load(nvs).or_else(creds::build_time);
        let mut me_ap = false;
        match &sta {
            Some((ssid, psk)) => {
                info!("wifi: STA to '{ssid}'");
                wifi.set_configuration(&Configuration::Client(sta_config(ssid, psk)))?;
            }
            None => {
                // Nothing to join: go straight to the provisioning AP.
                warn!("wifi: no credentials, starting provisioning AP");
                wifi.set_configuration(&Configuration::AccessPoint(ap_config()))?;
                me_ap = true;
            }
        }
        wifi.start()?;
        if sta.is_some() {
            wifi.connect()?;
        }
        state::AP_UP.store(me_ap, Ordering::Relaxed);
        Ok(Wifi {
            wifi,
            sta,
            boot: Instant::now(),
            last_try: Instant::now(),
            backoff: Duration::from_secs(2),
            ap_on: me_ap,
        })
    }

    /// One supervisor step; call about once per second from a non-control thread.
    pub fn poll(&mut self) {
        let connected = self.wifi.is_connected().unwrap_or(false);
        let has_ip = connected
            && self
                .wifi
                .sta_netif()
                .get_ip_info()
                .map(|i| !i.ip.is_unspecified())
                .unwrap_or(false);
        let was_up = state::STA_UP.swap(has_ip, Ordering::Relaxed);
        if has_ip && !was_up {
            if let Ok(info) = self.wifi.sta_netif().get_ip_info() {
                info!("wifi: STA up, ip={} gw={:?}", info.ip, info.subnet.gateway);
                if let Ok(mut s) = state::STA_IP.lock() {
                    *s = info.ip.to_string();
                }
            }
            state::STA_UPS.fetch_add(1, Ordering::Relaxed);
            self.backoff = Duration::from_secs(2);
            diag::log_heap("wifi-up");
        }
        if !has_ip && was_up {
            warn!("wifi: STA lost");
            self.boot = Instant::now(); // restart the 60 s fallback window
        }
        // Reconnect with capped exponential backoff. `connect` is a no-op error while
        // a connection attempt is in flight, which is fine.
        if self.sta.is_some() && !connected && self.last_try.elapsed() >= self.backoff {
            self.last_try = Instant::now();
            self.backoff = (self.backoff * 2).min(Duration::from_secs(30));
            if let Err(e) = self.wifi.connect() {
                warn!("wifi: reconnect failed: {e:?}");
            } else {
                info!(
                    "wifi: reconnect requested (next backoff {:?})",
                    self.backoff
                );
            }
        }
        if !self.ap_on && !has_ip && self.boot.elapsed() >= AP_FALLBACK_AFTER {
            self.enable_ap();
        }
        // Once STA is back, keep the AP up until reboot: the user may be mid-provisioning.
    }

    fn enable_ap(&mut self) {
        let Some((ssid, psk)) = self.sta.clone() else {
            return;
        };
        warn!(
            "wifi: no STA after {:?}, enabling provisioning AP '{AP_SSID}'",
            AP_FALLBACK_AFTER
        );
        let cfg = Configuration::Mixed(sta_config(&ssid, &psk), ap_config());
        match self.wifi.set_configuration(&cfg) {
            Ok(()) => {
                self.ap_on = true;
                state::AP_UP.store(true, Ordering::Relaxed);
                diag::log_heap("ap-up");
            }
            Err(e) => warn!("wifi: enabling AP failed: {e:?}"),
        }
    }
}
