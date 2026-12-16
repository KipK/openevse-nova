# Proposal

## Why

The owner's first setup over Nova's access point (2026-12-16) showed two problems. The phone did not open the setup page by itself, because the access point offers no name server, so the phone's connectivity check never reaches Nova. The last step then asked for a restart and pointed to `http://<hostname>.local`, which the user had to note and which many phones and users cannot resolve or find. The owner wants the simplest flow: the setup page opens by itself, a wrong Wi-Fi password is caught before the access point goes away, and the browser lands on Nova's new address without the user typing it.

## What Changes

- Captive portal on the access point only:
  - its DHCP announces 192.168.4.1 as the DNS server;
  - a DNS responder answers every A query with 192.168.4.1;
  - an HTTP GET or HEAD with a foreign Host (outside `/api/` and `/debug/`) gets only a redirect to `http://192.168.4.1/`. The Host allow-list still refuses API and debug requests with 403, and the station side is unchanged.
- Per-client portal release, at most 4 clients, keyed by lease address:
  - until the UI releases a client, its connectivity probes are redirected, so the OS opens the setup page;
  - after the release, they get the "internet OK" answer, so the phone stays on the access point and a real browser can reach 192.168.4.1.
  - New route `POST /api/v1/setup/portal-done`. It needs no session and exists only through the access point.
- Live Wi-Fi join while the access point stays up, with new route `POST /api/v1/installer/wifi-join`:
  - the outcome is reported in `info.network.join`: joined with the station address, or one of the reasons wrong password, not found, no address, not saved;
  - the settings are stored only after association and an address;
  - after a successful join the access point stays up until the next restart, and Nova restarts by itself 300 s after the join.
- First-run UI:
  - the portal window offers to continue in the real browser;
  - the Wi-Fi step joins live and shows the result;
  - the end page shows the station address and `<hostname>.local`, with a copy action that works on plain HTTP;
  - "Open Nova on my network" restarts the unit, and the page navigates to the new address once it answers.
  - The Settings Wi-Fi section uses the live join when it is opened through the access point.

## Capabilities

### New Capabilities
None.

### Modified Capabilities
None in `openspec/specs/`. All deltas target in-flight capabilities, with requirement names that are new or MODIFIED:
- `network` and `http-server` (`m1-firmware-integration`);
- `local-api` (`m1-api-v1`);
- `web-ui` (`m1-web-ui`).

Archive this change after those three (design D9).

## Out of scope

- The RFC 8910/8908 captive-portal API (DHCP option 114) and Android's Custom Tabs login. They need an HTTPS API with a valid certificate (M6). The design does not block them.
- A live join from the station side. It keeps `PUT installer/system` and a restart.
- DNS over TCP, IPv6 answers, and the Windows NCSI DNS check.
- An mDNS responder on the access point.
- QR codes, BLE or WPS provisioning, and showing the AP password on the LCD (M4).
- Tests with a real vehicle: owner validation list at the end of M1.

## Safety impact

No RAPI traffic, current or charge gate changes.

- **Rebinding guard.** It gets an exception on the access point only: a foreign-Host GET or HEAD outside the API receives a body-free redirect or a fixed probe answer, never Nova data.
- **Exposure window.** The access point, default password included, can stay up to 300 s longer after a successful join. Anyone on it gets user level, as today during setup.
- **Unattended restart.** It goes through the existing restart service, which waits for pending writes and the Off persistence.

Flagged for `safety-reviewer` (task 0.9).

## Impact

- `crates/api`: captive decisions, the DNS reply wrapper (new dependency `edge-captive`, design D2), the routes, `info.network.join`.
- `crates/config::wifi`: join gate, the policy keeps the access point after a join, the restart deadline.
- `firmware/esp32`:
  - `ap_dhcp.rs` (DNS option, DNS loop), `net.rs` (the access point's socket set on the heap);
  - `http.rs` (access-point path), `wifi.rs` and a join mailbox.
- `api/openapi.yaml`, `web-ui/`, `tests/l2/`.
- Image about +10–16 KB, inside the 96,560 B release headroom; UI about +3–6 KB, inside the 20,466 B embedded spare.
