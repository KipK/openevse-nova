//! Wi-Fi credentials: NVS (provisioned via the AP portal) wins over build-time env.
//! Build-time values come from the environment of the build only and are never committed.
use anyhow::Result;
use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs, NvsDefault};
use std::sync::{Arc, Mutex};

const NS: &str = "nova";

pub type SharedNvs = Arc<Mutex<EspNvs<NvsDefault>>>;

pub fn open(part: EspDefaultNvsPartition) -> Result<SharedNvs> {
    Ok(Arc::new(Mutex::new(EspNvs::new(part, NS, true)?)))
}

pub fn load(nvs: &SharedNvs) -> Option<(String, String)> {
    let nvs = nvs.lock().ok()?;
    let mut ssid = [0u8; 33];
    let mut psk = [0u8; 65];
    let s = nvs.get_str("ssid", &mut ssid).ok().flatten()?.to_string();
    let p = nvs
        .get_str("psk", &mut psk)
        .ok()
        .flatten()
        .unwrap_or("")
        .to_string();
    (!s.is_empty()).then_some((s, p))
}

pub fn build_time() -> Option<(String, String)> {
    let ssid = option_env!("NOVA_WIFI_SSID")?;
    let psk = option_env!("NOVA_WIFI_PSK").unwrap_or("");
    Some((ssid.to_string(), psk.to_string()))
}

pub fn store(nvs: &SharedNvs, ssid: &str, psk: &str) -> Result<()> {
    let nvs = nvs
        .lock()
        .map_err(|_| anyhow::anyhow!("nvs lock poisoned"))?;
    nvs.set_str("ssid", ssid)?;
    nvs.set_str("psk", psk)?;
    Ok(())
}
