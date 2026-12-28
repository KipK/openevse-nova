## Why

On a charger with a socket, the cable may carry less than the charger can give. The controller can read the rating of the cable (13, 20, 32 or 63 A) and never exceed it, but since version 9 this is off by default and Nova offers no way to turn it on. A 20 A cable on a 32 A charger is then not protected by the charger.

## What Changes

- The installer gets an option, "Detect the cable's maximum current", for controllers of version 9.
- It is meant for a **socket with a removable cable**. With an attached cable that has no rating resistor, the controller refuses every charge. The page says so before turning it on.
- Turning it off removes a protection: it needs a confirmation.
- Nova writes it only while no vehicle is connected, then reads the controller again to confirm.
- If the option itself blocks the controller at its start, the installer can still turn it off.
- This brings the first path for settings stored in the controller, which `m3-controller-installer-tools` will reuse.

The rating itself already works: once read, it is a cap like the others and shows as "cable".

## Out of scope

- Other controller settings.
- Version 8 controllers: detection is fixed at build time there; the page only shows it.
- Detection of the cable by Nova itself.

## Capabilities

### New Capabilities

- `controller-settings`: how an installer changes a setting stored in the controller, and the cable detection option.

### Modified Capabilities

- `rapi-link`: one installer path, with its bounds; the retries of `$FF` stay for the link's own requests only.
- `api-auth`: the cable detection joins the commands that need an installer grant.
- `web-ui`: the option.

## Safety impact

- Writes to the controller's EEPROM, under an installer session and a grant of 10 s at most, once per request, never from an automatic decision, MQTT or the open API.
- Turning it on can only lower a current or refuse a charge.
- Turning it off removes the cable cap: only by an installer, confirmed, without a vehicle.
- One exception to "state read as no vehicle": turning it off when a shorted cable input blocks the controller at its start, with the relay open. The controller does not read the vehicle then, so the page asks to unplug first.
- A `safety-reviewer` pass is required before implementation (done 2026-12-27) and before archiving.

## Impact

`rapi` (installer commands, `Link::submit_installer`), `evse-core`, `api` (one resource, OpenAPI), firmware command path, `web-ui`, `tools/nova-rapi-relay`, guides. API v1 additive. No new stored record: the controller keeps the value.
