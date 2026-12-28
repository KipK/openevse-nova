## Why

The two-line display of the charger is written by the controller alone. It says "sleeping" for every pause, whatever the cause, and it cannot show the address of the web page, the next start or the current allowed by Nova.

A charger that comes from the original Wi-Fi firmware by an update has a worse problem: that firmware stopped the controller from writing, so the display stays on its last text until the controller restarts.

## What Changes

- With the option on, Nova writes the display (two lines of 16 characters) through the controller: the state and its main figure on the first line; the energy of the session, the next start or end and the address of the web page in turn on the second.
- A pause shows its cause; a hot charger shows that its current is lowered.
- One setting: the charger's own text (by default), English or French.
- The backlight takes the colours of the light and goes off after the same delay, but stays on during a charge.
- Nova takes the display only from controllers of version 8.2 or later. Older ones do not show their faults on a display that Nova has taken.
- During a fault, and with the option off, the controller has its display back. Nova says so after each sync, which also frees a display left by another firmware.
- The page "Light" becomes "Light and screen".

## Out of scope

- Colour touch screens (no hardware to test).
- Menus on the display, messages sent from Home Assistant, the name of the access point during the first setup.
- Temperature, total energy, state of charge, time of day and a 12-hour clock: later, if a user misses them.
- The type of backlight that is fitted: `installer/controller/display`, page Firmware, from `m3-controller-installer-tools`.

## Capabilities

### New Capabilities

- `controller-display`: what Nova writes on the display and when.

### Modified Capabilities

- `api-auth`, `web-ui`: the page Light becomes Light and screen; its new setting.
- `config`: one optional entry of the system record.
- `local-api`: a resource for it.
- `rapi-link`: display commands, always last and never counted as a link failure.
- `rapi-protocol`: the display commands; a colon is allowed in a text.

## Safety impact

No effect on current, pause or authorization. The risks are the shared serial link and a display that lies:

- a display command leaves only when nothing else waits, so it can delay a control frame by one exchange, like any poll;
- if Nova stops for good or the link is down, the display keeps its last text and backlight. The controller still shows its own faults: Nova never takes the display of a version that would not.

A `safety-reviewer` pass is required, since the RAPI scheduling changes.

## Impact

`rapi` (three volatile commands, scheduling), `evse-core` (a text module, tested on the host), firmware (the task of the light), `config`, `api`, `web-ui`, `tools/nova-rapi-relay`, guides. No new dependency. Image size and stack to record.

Starts from the specs as they are once `m3-cable-current-detection`, `m3-settings-by-subject`, `m3-controller-installer-tools`, `m3-schedule-random-start` and `m4-status-led` are archived, in that order.
