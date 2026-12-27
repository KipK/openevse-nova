## Why

The Wi-Fi board carries colour LEDs that tell at a glance what the charger does. Nova does not drive them: they stay off, or keep the last colour left by the previous firmware. The owner asked for them on 2026-12-09, with a brightness setting and without a light that stays on all night.

## What Changes

- The LEDs show the state of the charger by a colour, and a missing network by blinking.
- They dim or go off after a time without a change, and light up again on a new state, a press of the front button or a warning. A fault stays visible. A network that comes and goes does not light them.
- A page "Light" in Settings, group Charger, before Firmware: brightness, brightness at rest, time before rest. It asks for the installer password unless the installer opens it, like the other pages.
- A short red, green, blue test at start.
- The size limit of the web UI goes from 126,976 to 131,072 B, for this page and for `m4-controller-display` (owner, 2026-12-27).

## Out of scope

- The display of the controller: `m4-controller-display`. It will use the same page.
- Choosing the colours, other effects, boards with another LED wiring.
- Finding out whether the board has LEDs: they cannot be detected.

## Capabilities

### New Capabilities

- `status-led`: what the LEDs show and when they rest.

### Modified Capabilities

- `api-auth`: one page more that can be open.
- `config`: three optional entries of the system record.
- `http-server`: the size limit of the UI.
- `local-api`: a resource for the settings.
- `web-ui`: the page, and the size limit.

## Safety impact

None on the charge: the LEDs read the published state and send nothing to the controller. The driver runs on the network core. The LEDs are a convenience, not a safety signal, and a guide says so. GPIO17 is the data line: emulator images, which use this pin for RAPI, are never flashed on a real board, as today.

## Impact

`evse-core` (colour and rest logic, host-tested), firmware (RMT driver, one task), `config`, `api`, `web-ui`, guides. No new dependency. Image size and stack to record.

Starts from the specs as they are once `m3-cable-current-detection`, `m3-settings-by-subject` and `m3-controller-installer-tools` are archived.
