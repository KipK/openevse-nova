# Proposal

## Why

The owner's first setup over Nova's access point (2026-12-16) showed two problems. The phone did not open the setup page by itself, because the access point offers no name server, so the phone's connectivity check never reaches Nova. The last step then asked for a restart and pointed to `http://<hostname>.local`, which the user had to note and which many phones and users cannot resolve or find. The owner wants the simplest flow: the setup page opens by itself, a wrong Wi-Fi password is caught before the access point goes away, and the browser lands on Nova's new address without the user typing it.

## What Changes

- Captive portal on the access point only:
  - its DHCP announces 192.168.4.1 as the DNS server;
  - a DNS responder answers every A query with 192.168.4.1;
  - an HTTP GET or HEAD with a foreign Host (outside `/api/` and `/debug/`) gets only a redirect: a connectivity probe to `http://192.168.4.1/?portal`, anything else to `http://192.168.4.1/`. The Host allow-list still refuses API and debug requests with 403, and the station side is unchanged.
  - Probes are never answered as "internet OK": no per-client release (design D4, probe 0.3).
- Live Wi-Fi join, through the access point and through the station, with new route `POST /api/v1/installer/wifi-join`:
  - the outcome is reported in `info.network.join`: joined with the station address, or one of the reasons wrong password, not found, no address, not saved, failed;
  - the settings are stored only after association and an address; a failed join stores nothing and returns to the previous network; if the store's verdict is lost, Nova restarts and the stored record decides;
  - the stored password is reused only to rejoin the stored network, never offered to another SSID;
  - a Wi-Fi change applies without a restart (owner decision 2026-12-17); through the station the unit waits 1 s before it leaves its network, so the reply gets out;
  - after a successful join made with the access point up, the access point stays up until the next restart, and Nova restarts by itself 300 s after the join.
  - **BREAKING (in-flight API v1, unpublished)** the join is the only way to set the station network (owner answer 2026-12-17): `PUT installer/system` no longer accepts `wifi_ssid` or `wifi_psk` (400 `invalid_body`, the unknown-field rule); GET still reports the SSID and whether a password is set. API v1 is unpublished: `api_version` stays 1.
- First-run UI:
  - the first portal page offers "Open in browser" (Android: an `intent:` link to `http://<hostname>.local/` that closes the portal window and opens the browser, so a reload after the network change still finds Nova; iPhone, iPad and Mac: a page with Apple's success content, with a hint naming `http://192.168.4.1` if no browser opens; no link on other systems), "Continue here", and the address with a copy action that works on plain HTTP;
  - the Wi-Fi step joins live and shows the result;
  - the end page shows the station address and `<hostname>.local` before any restart;
  - "Open Nova on my network" restarts the unit, and the page navigates to the new address once it answers, when the browser kept the page.
  - The Settings Wi-Fi section uses the live join on both interfaces; through the station it explains how to find Nova if the page loses it.

## Capabilities

### New Capabilities
None.

### Modified Capabilities
None in `openspec/specs/`. All deltas target in-flight capabilities, with requirement names that are new or MODIFIED:
- `network` and `http-server` (`m1-firmware-integration`);
- `local-api` (`m1-api-v1`);
- `web-ui` (`m1-web-ui`);
- `config` (`m1-config`): a network set by a Wi-Fi join is tried before its write and applies without a restart (design Review 0.8 R1).

Archive this change after those four (design D9).

## Out of scope

- The RFC 8910/8908 captive-portal API (DHCP option 114) and Android's Custom Tabs login. They need an HTTPS API with a valid certificate (M6). The design does not block them.
- Answering connectivity probes as "internet OK" (a per-client release): probe 0.3 showed no effect on Android (design D4). It can come back as an additive route.
- DNS over TCP, IPv6 answers, and the Windows NCSI DNS check.
- An mDNS responder on the access point.
- QR codes, BLE or WPS provisioning, and showing the AP password on the LCD (M4).
- Tests with a real vehicle: owner validation list at the end of M1.

## Safety impact

No RAPI traffic, current or charge gate changes.

- **Rebinding guard.** It gets an exception on the access point only: a foreign-Host GET or HEAD outside the API receives only a body-free redirect, never Nova data.
- **Exposure window.** The access point, default password included, can stay up 300 s longer after a successful join made on it, plus at most 63 s for a join running at the deadline and 60 s for the unattended restart's wait for pending writes. Anyone on it gets user level, as today during setup, and so reads the home SSID and Nova's LAN address in `info` (residual, design D6). The device address in the Host allow-list becomes per interface, so a home LAN on 192.168.4.0/24 gives its host 192.168.4.1 no access through the station (safety review 0.9 S4).
- **Comms loss.** A join cuts the station link for about 0.6 s on success, and up to about 63 s plus the reconnection on failure. MQTT, meter feeds and the API pause as on any Wi-Fi outage; the existing data-expiry rules apply.
- **Unattended restart.** It goes through the restart service in a patient mode: the same waits for pending writes and the Off persistence, re-checked every 1 s, cut only after 60 s instead of 2000 ms, so a user's Off just before it is never lost (safety review 0.9 S1).

Flagged for `safety-reviewer` (task 0.9).

## Impact

- `crates/api`: captive decisions, the DNS reply wrapper (new dependency `edge-captive`, design D2), the join route, `info.network.join`.
- `crates/config::wifi`: join gate, the join sequence, the policy keeps the access point after a join made on it, the restart deadline.
- `firmware/esp32`:
  - `ap_dhcp.rs` (DNS option, DNS loop), `net.rs` (the access point's socket set on the heap);
  - `http.rs` (access-point path), `wifi.rs` and a join mailbox.
- `api/openapi.yaml`, `web-ui/`, `tests/l2/`.
- Image about +12–15 KB (probe 0.2 measured the captive part at about 9.2 KB), inside the 95,680 B release headroom; UI about +3–6 KB, inside the 20,275 B embedded spare.
