# Round figures on the Charge screen

## Why

First charges on the owner's charger (2026-12-30): during load shedding the allowed maximum read 19.921 A. The controller only takes whole amperes (`$SC n`), and Nova already sent it 19: the figure shown was the raw cap, not the current in force. The measured current was hidden as soon as the car gave its battery level.

## What Changes

- The state, the `limit` event and MQTT give `permitted_ma` and every cap of `limits.caps` in whole amperes, rounded down: what the controller is told. Home Assistant and its card follow. Nothing changes in the current sent.
- The web page shows figures with one decimal at most.
- The measured current is shown with the power, in smaller type, in the state block of the Charge screen. Its own tile goes away.
- The details no longer show "—" for a link and a cable in order: "OK", and "32 A or more". The controller lowers its maximum for a weaker cable and never gives the rating, so a new member of the state, `limits.cable_at_least_ma`, says what the cable carries at least.

## Capabilities

### Modified Capabilities

- `local-api`: caps and permitted current in whole amperes.
- `web-ui`: one decimal at most; current beside the power.

## Impact

`crates/api` (state, event), `api/openapi.yaml`, `api/mqtt.md`, `web-ui`, the user guides. `crates/rapi` and `crates/evse-core` keep and pass on the reading of the cable. No RAPI command, no cap, no stored format changes.
