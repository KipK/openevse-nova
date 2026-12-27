# Proposal

## Why

Owner, 2026-12-26: the Home Assistant card shows the progress of a charge by filling its state block, and each state by a large icon. Both are read at a glance. The Charge screen of Nova should do the same. The owner approved version A of the mockup the same day.

## What Changes

- The status block of the Charge screen becomes a gauge. It fills with the car's battery or, without one, with the progress of the charge limit. A dashed line marks the battery level where the charge stops.
- Without anything to follow, the block is a plain colour.
- A large outline icon behind the text shows the state: charging, unplugged, plugged in, paused, sun, schedule, Boost, load shedding, limit reached, fault, charger data missing.
- The block takes the colour of the state: green while charging, blue while waiting or paused, amber for a warning, red for a fault, neutral when unplugged or Off.
- The "Allowed maximum" block is no longer green: only the state keeps a colour. It stays amber while the controller link is lost.
- The drawing of the cable during a charge is removed. On a phone the block gets shorter.

**Out of scope**: any change to commands, texts, the API, the details window, the other pages, the size limit of the UI; the mark of the car's own limit (it stays on the slider); animations.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: the status block shows progress and state; the colour of the allowed maximum block.

## Impact

- `web-ui`: `Charge.svelte`, `Icon.svelte`, `lib/charge.ts`, `lib/health.ts`, `tokens.css`, `tokens.pairs.json`, their tests, and the committed assets in `firmware/esp32/ui/`.
- Size, measured on the mockup with the compressor of the firmware: +396 B, from 115,516 B to 115,912 B, for a limit of 118,784 B.
- The pictures of the Charge screen in `docs/images/`.
- No Rust code, no stored setting, no new dependency.

**Safety impact**: none on the charge. The change only reads the state already received; the current allowed, the gates and the commands are untouched. The risk is a misleading display, covered by the scenarios on missing and old values.
