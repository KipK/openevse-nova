# Proposal

## Why

Nova serves only a placeholder page. Plan M1 item 8 asks for the Web UI v1. The owner approved Direction B "Signal" and its behaviour rules on 2026-12-14, with three binding decisions: the data flow, the display of a lost controller link, and the v1 scope.

## What Changes

- A Svelte 5 UI in `web-ui/`:
  - mobile first, light and dark themes, FR and EN locale files;
  - built into `firmware/esp32/ui/` as two assets, ≤ 102,400 B gzip in total, served from the image.
- Data flow: one `GET /api/v1/state`, then the `/api/v1/events` WebSocket. No polling. The UI resyncs on reconnect, after silence and after a firmware change.
- Three distinct health layers: browser ↔ Nova, Nova, Nova ↔ controller. A lost controller link is a major fault: no fallback current, values greyed, commands disabled.
- Screens:
  - the fixed Charge screen (Normal/Off, pause/resume, permanent and temporary limit) with its details;
  - Settings: Wi-Fi with scan, Status, Installer (PIN, lockout, first PIN, limits, system, AP password, restart, factory reset, firmware update), and the developer zone hosting the `m1-debug-console` view;
  - first-run setup over the access point;
  - M2+ placeholders.
- Additive API:
  - state `measurements.charge_time_s`, `measurements.lifetime_energy_wh`, `vehicle_connected`, `limits.caps`;
  - info `controller`, `network`;
  - `POST /api/v1/installer/wifi-scan`;
  - a WebSocket state at least every 5 s;
  - a stricter UI CSP.

## Capabilities

### New Capabilities
- `web-ui`: data flow and resync, health layers, command feedback, Charge, Settings, installer and first-run behaviour, i18n, themes, accessibility, size budget.

### Modified Capabilities
None in `openspec/specs/`. ADDED-only deltas on in-flight capabilities: `local-api` (`m1-api-v1`), and `network` and `http-server` (`m1-firmware-integration`). Archive this change after both (design D9).

## Out of scope

- M2+ features behind the placeholders.
- Run-time language packs (the loader allows them).
- A UI copy in the FS partition.
- Hashed asset names.
- A captive portal.
- A test join of new Wi-Fi credentials.
- Heap statistics.
- TLS, OCPP and TFT (M6). Nothing here blocks them: the stream follows the page scheme.

## Safety impact

The UI sends current, mode, pause/resume, commissioning, restart, factory-reset and firmware commands.

- Every limit stays server-side.
- The UI never re-sends a command whose outcome is unknown.
- It never shows a stale value as live, nor a fallback current.
- It disables commands while the controller link is down.
- It warns before commissioning with a vehicle plugged in.

The API additions reuse existing `$GS`, `$GU` and `$GV` readings and add no RAPI traffic. The scan touches the radio, not control (probes 0.2 and 0.3). Flagged for `safety-reviewer` (0.7, 9.3).

## Impact

- `web-ui/` (runtime dependency `svelte`) and `firmware/esp32/ui/`; CI job `ui`.
- `api/openapi.yaml` (1.1) and `crates/api`: DTOs, the scan route, `scan_failed`, the keepalive, `STATE_BUF`.
- `crates/evse-core`: `ChargerState` fields.
- `firmware/esp32`: the scan in the `wifi` task, `info.network`, the CSP, the UI gate in `build.rs`.
- `tests/l2`.
- Image: up to about +110 KB. Release esp32 fits under the gate; `test esp32s3` does not (owner Q1).
