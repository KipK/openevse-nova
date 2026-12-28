## Why

The screen that Nova writes always goes dark with the light at rest. The owner asked on 2026-12-28 for the choice: some want to read the charger at any time without waking it.

## What Changes

- One more choice under the screen text, offered when Nova writes the screen: "Turn the screen off at rest", on by default, as today.
- Off: the backlight keeps the colour of the state while the LEDs rest, and the details of the second line go on in turn.
- The LEDs rest as before: they have their own brightness at rest.

## Out of scope

- The charger's own text: the controller lights it.
- Another delay for the screen, or a dimmed backlight: the controller only turns it on or off.

## Capabilities

### Modified Capabilities

- `controller-display`: the backlight at rest.
- `config`: one optional entry of the system record.
- `local-api`: one field of `installer/display-text`.
- `web-ui`: the choice on the page Light and screen.

## Safety impact

None on the charge. A screen that stays lit sends the display commands of a charge at rest too, at most one every 4 s for the second line, behind every other frame (`m4-controller-display` D2, D8). Faults stay with the controller.

## Impact

`evse-core`, `config`, `api`, one line of the firmware, `web-ui`, guides. `off_at_rest` is required in the `PUT`: the API is not published yet, and no other client writes this resource.
