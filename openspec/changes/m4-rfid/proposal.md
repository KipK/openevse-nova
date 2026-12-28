# Proposal

## Why

Anyone who can reach a home charger can plug in. After setup, a driver should be able to start, stop and restart charging with a badge alone, even without Wi-Fi.

## What Changes

- Leave access free by default. On the password-protected Access page, name a badge and present it, remove it or require a known badge.
- Tap before or after plugging in to start. Tap the same badge to stop. Any known badge can stop a charge started remotely without one. No app, button or separate Resume is needed. Respect the selected mode. A tap can cancel a wait for sun or a slot. Forget permission at unplug or restart. A failing reader is shown and prevents new starts. It never stops a charge already authorized, nor does a short cut of the controller link.
- By default even Resume requires the badge. A separate opt-in lets **any LAN client** use Resume without one for the connected vehicle. Warn before enabling it. MQTT and Home Assistant also require the existing command switch. Plugging in alone still grants nothing.
- Identify the bench reader with a read-only OTA probe first. Plan for PN532 unless the result calls for another reader.

## Capabilities

### New Capabilities

- `rfid-access` covers the reader, local decisions, enrollment and the optional remote start.

### Modified Capabilities

- `charge-constraints` adds the RFID gate.
- `charge-control` handles local starts and stops and keeps vehicle detection during an RFID wait.
- `session-limits` treats an accepted badge start like Resume.
- `boost` ends a running Boost on a badge stop.
- `debug-console` blocks a diagnostic wake while access is closed.
- `config` stores and resets the badge list and policy together.
- `api-auth` assigns management to Access.
- `local-api` exposes management and anonymous status.
- `mqtt` reflects the wait on the existing Home Assistant switch.
- `web-ui` adds badge controls, warnings and a start action, and drops the Home Assistant placeholder from Settings.
- `controller-display` shows the result at the charger.
- `status-led` wakes the LEDs and backlight on a tap.

## Safety impact

The reader reports taps. The charging core applies permission and the requested start or stop together. The reader sends no RAPI commands and controls neither current nor relay. Nova is assumed always present (owner, 2026-12-28). The design and its safety are reviewed before coding.

## Impact

Changes span `evse-core`, `config`, `nvs-map`, `rapi`, API, MQTT, ESP32 firmware, the embedded UI and both guides. L1 host and L2 simulated checks precede owner L3 reports. No hardware result is assumed.

## Out of scope

OCPP, external authorization services, accounts, roles, per-user energy, badge writing, front-button changes, a speculative second driver and badge names in history.
