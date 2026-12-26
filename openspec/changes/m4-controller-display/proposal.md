## Why

The two-line display of the charger is written by the controller alone. It says "sleeping" for every pause, whatever the cause, and it cannot show the address of the web page, the time of the next start or the current allowed by Nova.

## What Changes

- Nova writes the display (two lines of 16 characters) through the controller: state and main figure on the first line, details in turn on the second.
- A pause shows its cause; a hot charger shows that its current is lowered.
- Settings: language (French or English), 12 or 24 hour clock, time before the backlight goes off, and an option to leave the display to the controller.
- During a fault, the controller keeps its own message.

## Out of scope

- Colour touch screens (no hardware to test).
- Menus on the display, messages sent from Home Assistant.
- The type of backlight, set in `m3-controller-installer-tools`.

## Capabilities

### New Capabilities

- `controller-display`: what Nova writes on the display and when.

### Modified Capabilities

- `rapi-link`: display commands, always last.
- `config`: display settings.
- `local-api`: a resource for them.
- `web-ui`: the settings.

## Safety impact

No effect on current, pause or authorization. The risks are the shared serial link and a display that lies:

- display commands wait behind every other command and are never retried;
- if Nova stops, the display keeps its last text until Nova is back.

A `safety-reviewer` pass is required, since the RAPI scheduling changes.

## Impact

`rapi` (three volatile commands, scheduling), a host-tested text module, `config`, `api`, `web-ui`, `tools/nova-rapi-relay`, guides. Image size to record.
