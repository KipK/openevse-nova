## Why

Some settings live in the controller and Nova cannot reach them. The missing one that matters most is its maximum current: controller firmware 9.0 starts at 24 A, so a 32 A installation stays at 24 A. The service level can also be detected wrongly outside North America, and an installer cannot correct a current reading that is off.

## What Changes

The Installer section gets a "Controller" page, on the path built by `m3-cable-current-detection`:

- **Maximum current** of the controller, never above Nova's installer maximum.
- **Hardware maximum**, which the controller accepts once in its life: offered only when it was never set.
- **Service level** 1 or 2, changed in Off. Automatic detection is shown but not offered.
- **GFCI self-test** on or off, for a circuit that already has its own GFCI. No warning when off; a confirmation if the test has just failed.
- **Other safety checks**, boot lock included: a check found off can be turned back **on**. Nova never turns one off (owner decision, 2026-12-26).
- **Current sensor calibration**: scale and offset.
- **Display backlight type**: colour or monochrome.
- **Reset of the fault counters**, on controller firmware that offers it.

## Out of scope

- Turning off any check other than the GFCI self-test.
- Thermal thresholds: the controller keeps its own (owner decision, 2026-12-26).
- Voltage calibration: the controllers in use do not measure the voltage.
- An assistant that computes the calibration.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `controller-settings`: the settings above, with their bounds and confirmations.
- `rapi-link`: more commands on the installer path.
- `api-auth`: these commands need an installer grant.
- `web-ui`: the "Controller" page.

## Safety impact

- Writes the controller's EEPROM. Same rules as the cable detection: installer session, no vehicle, one write, read back.
- Raising the controller's maximum raises the current it uses alone after a restart, before Nova speaks. Hence the bound by Nova's installer maximum.
- Writing the maximum or the service level also changes the current in force at once: Nova puts it back in the very next frame, and needs a verified heartbeat before. The current that a service level brings is not known, so the level is changed only while the controller sleeps, in Off.
- The GFCI self-test can be turned off while its own failure blocks the controller, without a vehicle. Without that, a failed test would leave no way back from Nova. The protection itself may be dead then: the page says so and asks for a confirmation.
- With the boot lock on, a charger whose Nova is stopped does not charge after a restart. The page says so before.
- The hardware maximum can never be corrected: never below the installer maximum, and a confirmation.
- A wrong calibration falsifies the energy and the controller's over-current check: each write is bounded.
- `safety-reviewer` pass required before implementation (done 2026-12-27) and before archiving.

## Impact

`rapi`, `evse-core`, `api`, `web-ui`, `tools/nova-rapi-relay`, guides. API v1 additive. Image size to record.
