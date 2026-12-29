# Proposal

## Why

A working charger can become unreachable after a router change. Someone who loses the installer password currently needs a computer and USB to start over. The Wi-Fi board's own button can offer both kinds of recovery.

## What Changes

- On supported boards, one hold and release brings up the existing protected access point for 300 s. A much longer hold followed by a separate confirmation requests a full factory reset when unplugged.
- Show progress on the status LEDs and on a Nova-controlled display. Explain the irreversible loss of settings, credentials, badges, energy and history in both installation guides.
- Reuse the reset latch, ordered erase and restart. Include the input token from `m3-http-inputs` and respect `m4-reader-bus-guard`.

## Capabilities

### New Capabilities

- `physical-recovery` covers the board button, gesture recognition and admission to the existing reset path.

### Modified Capabilities

- `network` allows the access point to coexist temporarily with a connected station.
- `status-led` gives feedback while an action is pending.
- `controller-display` shows recovery prompts on the second line.

## Safety impact

Physical access to the board now permits destructive recommissioning. Require deliberate confirmation, a healthy writable unit and fresh evidence of no vehicle before erase. Keep every network authorization check and every charge gate. A failed reset may leave mode Off. Document the exposure of open pages on the access point and the need to reclaim the unit after reset.

## Out of scope

No PIN retrieval or PIN-only reset, repair of corrupt storage, remote gesture, change to the controller's front button, new RAPI commands or new network endpoint. USB remains the fallback if recovery cannot run.

## Impact

`crates/api`, `crates/config`, `crates/evse-core`, `firmware/esp32`, L2 fixtures and bilingual guides. Coordinate exclusive operations with `m5-config-backup-restore`. No new persistent setting.
