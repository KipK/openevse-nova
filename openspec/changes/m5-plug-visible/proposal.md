# The plug is always visible

## Why

First charges on the owner's charger (2026-12-31). After a reached limit the light and the screen were off; unplugging the car did not wake them, and the page still said "paused" 40 s later. During a pause, nothing on the Charge screen said whether the car was plugged in, while the Home Assistant card shows it.

## What Changes

- Plugging in or unplugging wakes the light and the screen, whatever the state shown, mode Off and user pause included.
- A pause that only waits for the controller to wake, once the car is gone, is reported as "disconnected": light, screen, page, MQTT and Home Assistant follow at once. A pause that somebody chose, or a closed gate, stays shown.
- The status block of the Charge screen has a badge, "Plugged in" or "Unplugged", wherever its title does not say it. The same line leaves the details.

Out of scope: when the controller itself is woken, which does not change; a false battery level from a car's cloud; the Home Assistant card, which has its badge.

## Capabilities

### Modified Capabilities

- `charge-control`: the status after an unplug.
- `firmware-update`: the status after a crash without a vehicle.
- `status-led`: a move of the plug ends the rest; the backlight follows (`controller-display` already refers to it).
- `web-ui`: the badge. Two setup texts are shorter, to make room.

## Safety impact

None on the current, the gates or the RAPI frames: only the published status changes. The hand-over of a pause to the next start of Nova keeps using the internal status, so a restart just after an unplug still wakes the controller by itself.

## Impact

`crates/evse-core` (status, light), `firmware/esp32` (one input of the light), `web-ui`. No API member, setting or stored format changes.
