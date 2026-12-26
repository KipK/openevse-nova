## Why

On a charger in a shared or public place, anyone who passes can stop a charge with the front button. The upstream firmware can turn the button off; Nova cannot.

## What Changes

- A setting "Front button", on by default. When off, a press does nothing to the charge; Nova only notes it.
- The page says when the setting has no effect because the controller does not hand its button to Nova. This is the case of the Wi-Fi builds of controller firmware 9.0, where the button has no function at all.

## Out of scope

- The button of the Wi-Fi board (access point, reset): M4.
- Other actions for a short or a long press.
- Any change to the `$FF B` handling.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `charge-control`: a locked button changes nothing.
- `config`: the setting is kept.
- `local-api`: read and write the setting.
- `web-ui`: the switch.

## Safety impact

The button is a convenience, not an emergency stop: Nova already ignores it in mode Off, and a user can always unplug or cut the power. With the lock on, the web UI, MQTT and mode Off still stop the charge. No RAPI command is added. The lock is refused while Nova does not own the button, so it can never look active without being so.

## Impact

`evse-core` (one condition), `config` (one optional entry of the user record), `api`, `web-ui`, guides. Small.
