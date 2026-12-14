# Proposal

## Why

Nova serves only a placeholder page. Plan M1 item 8 asks for the Web UI v1. The owner approved Direction B "Signal" and its behaviour rules on 2026-12-14, with three binding decisions: the data flow, the display of a lost controller link, and the v1 scope.

## What Changes

- A Svelte 5 UI in `web-ui/`:
  - mobile first, light and dark themes, FR and EN locale files;
  - built into `firmware/esp32/ui/` as two assets, ≤ 61,440 B (60 KB) gzip in total (owner Q1), compressed with zopfli in `build.rs` (no Node in the firmware build), served from the image.
- Data flow: one `GET /api/v1/state`, then the `/api/v1/events` WebSocket, which also carries `info`, the installer revision numbers and, on subscription, the developer console. No polling and no refresh control (owner Q3, Q4). One HTTP request at a time, for the access point's 2 connections. The UI resyncs on reconnect, after silence and after a firmware change.
- Three distinct health layers: browser ↔ Nova, Nova, Nova ↔ controller. A lost controller link is a major fault: no fallback current, values greyed, charge commands disabled; installer actions stay available (owner S1).
- Screens:
  - the fixed Charge screen (Normal/Off, pause/resume, permanent and temporary limit) with its details;
  - Settings: Wi-Fi with scan, Status, Installer (PIN, lockout, first PIN, limits, system, AP password, restart, factory reset, firmware update), and the developer zone hosting the `m1-debug-console` view, streamed over the WebSocket (this change moves that console's transport from polling to the stream, design D16 and D18);
  - first-run setup over the access point;
  - M2+ placeholders.
- Additive API:
  - state `measurements.charge_time_s`, `measurements.lifetime_energy_wh`, `vehicle_connected`, `limits.caps`, `installer.limits_rev`, `installer.system_rev`;
  - info `controller`, `network`;
  - `POST /api/v1/installer/wifi-scan`;
  - a WebSocket state at least every 5 s, and an `info` message after the first state and on change;
  - a stricter UI CSP;
  - 4 long-lived slots instead of 3 (Home Assistant + 3 viewers, owner 2026-12-14; design D19).

## Capabilities

### New Capabilities
- `web-ui`: data flow and resync, health layers, command feedback, Charge, Settings, installer and first-run behaviour, i18n, themes, accessibility, size budget.

### Modified Capabilities
None in `openspec/specs/`. ADDED-only deltas on in-flight capabilities: `local-api` (`m1-api-v1`), and `network`, `http-server` and `firmware-runtime` (`m1-firmware-integration`). Archive this change after both (design D9). `m1-debug-console` gets its transport edits from task 11.1 (design D18).

## Out of scope

- M2+ features behind the placeholders.
- Run-time language packs and their validation (design D11).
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
- It disables the charge commands while the controller link is down or Nova stalls; installer actions keep their own server-side guards.
- It warns before commissioning with a vehicle plugged in.

The API additions reuse existing `$GS`, `$GU` and `$GV` readings and add no RAPI traffic. The scan touches the radio, not control, and never changes the radio mode (probes 0.2 and 0.3). Installer data never goes on the open WebSocket. Flagged for `safety-reviewer` (0.7, 9.3).

## Impact

- `web-ui/` (runtime dependency `svelte`) and `firmware/esp32/ui/`; CI job `ui`.
- `api/openapi.yaml` (1.1) and `crates/api`: DTOs, the scan route, `scan_failed`, the keepalive, `STATE_BUF`.
- `crates/evse-core`: `ChargerState` fields.
- `firmware/esp32`: the scan in the `wifi` task and AP+STA whenever the access point is up, `info.network`, the CSP, the UI gate and zopfli in `build.rs`; `build.sh` gates `test`/`emu` images at 1,474,560 B.
- `tests/l2`.
- Image: about +72 KB (UI at its 60 KB budget plus code). Release esp32 stays about 54 KB under its 1,074,560 B gate; `test`/`emu` images get 1,474,560 B (owner Q1).
