## Why

The Wi-Fi board carries colour LEDs that tell at a glance what the charger does. Nova does not drive them: they stay off, or keep the last colour left by the previous firmware. The owner asked for them on 2026-12-09, with a brightness setting and without a light that stays on all night.

## What Changes

- The LEDs show the state of the charger by a colour, and the state of the Wi-Fi by an effect when there is no network.
- They dim or go off after a time without a change, and light up again on a change, a button press or a warning. A fault stays visible.
- Settings: brightness, brightness at rest, time before rest.
- A short red, green, blue test at start.

## Out of scope

- The display of the controller: `m4-controller-display`.
- Choosing the colours, other effects, boards with another LED wiring.

## Capabilities

### New Capabilities

- `status-led`: what the LEDs show and when they rest.

### Modified Capabilities

- `config`: three optional settings.
- `local-api`: a resource for them.
- `web-ui`: the settings.

## Safety impact

None on the charge: the LEDs read the published state and send nothing to the controller. The driver runs on the network core. The LEDs are a convenience, not a safety signal, and a guide says so. GPIO17 is the data line: test images that use this pin for RAPI are never flashed on a real board, as today.

## Impact

`evse-core` or a small host-tested module (colour and rest logic), firmware (RMT driver, one task), `config`, `api`, `web-ui`, guides. No new dependency planned. Image size and stack to record.
