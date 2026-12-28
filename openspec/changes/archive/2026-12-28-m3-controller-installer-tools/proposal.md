## Why

Some settings live in the controller and Nova cannot reach them. The missing one that matters most is its maximum current: controller firmware 9.0 starts at 24 A, so a 32 A installation stays at 24 A. The service level can also be detected wrongly outside North America, and an installer cannot correct a current reading that is off.

## What Changes

An installer can change these settings of the controller, on the path built by `m3-cable-current-detection`:

- **Maximum current** of the controller, never above Nova's installer maximum.
- **Hardware maximum**, which the controller accepts once in its life: offered only when it was never set.
- **Service level** 1 or 2, changed in Off. Automatic detection is shown but not offered.
- **Safety checks**, each on or off, as in the upstream firmware (owner decision, 2026-12-27, which replaces that of 2026-12-26): GFCI self-test, diode, ventilation, ground, stuck relay, temperature, over-current and boot lock. Turning one off needs a confirmation. A lasting warning shows while one is off, except for the GFCI self-test.
- **Current sensor calibration**: scale and offset.
- **Display backlight type**: colour or monochrome.
- **Reset of the fault counters**, on controller firmware that offers it.
- **Restart the controller**: a button on the Firmware page (moved here from `m3-settings-by-subject`).

## Out of scope

- Thermal thresholds: the controller keeps its own (owner decision, 2026-12-26).
- The pages themselves, and which of them ask for the password: `m3-settings-by-subject`, built first. Design D10 says which page each setting joins.
- Voltage calibration: the controllers in use do not measure the voltage.
- An assistant that computes the calibration.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `controller-settings`: the settings above, with their bounds and confirmations.
- `controller-health`: the over-current check reads off by the temperature flag too.
- `local-api`: the restart of the controller.
- `rapi-link`: more commands on the installer path, and the restart, which ends in another way than a write.
- `api-auth`: these commands need an installer grant; the restart, the display type and the calibration can come from an open page.
- `web-ui`: what is shown, said and asked for each setting.

## Safety impact

- Writes the controller's EEPROM. Same rules as the cable detection: no vehicle, one write, read back, and an installer session. Only the calibration, the display type and the restart can do without the session, when the installer opened their page.
- Raising the controller's maximum raises the current it uses alone after a restart, before Nova speaks. Hence the bound by Nova's installer maximum.
- Writing the maximum or the service level also changes the current in force at once: Nova puts it back in the very next frame, and needs a verified heartbeat before. The current that a service level brings is not known, so the level is changed only while the controller sleeps, in Off.
- The restart is refused while the relay may be closed or a vehicle charges, with a vehicle in a fault, and whenever it could hide a stuck relay (design D13).
- An installer can turn off a check that protects people. Never from MQTT, the open API, the console or an automatic decision; one at a time, confirmed, with a sentence on what is no longer protected.
- A check whose failure blocks the controller can be turned off in that state, without a vehicle flag. Without that, it would leave no way back from Nova. One case stays without a sure way back: an overheating reported by a wrong sensor while the boot lock is off (D9). The state does not always tell which fault it is: design D9 lists what this lets through.
- Turning the boot lock off ends the wait at start at once, so it is accepted at start only while the controller sleeps. After that the charger can charge by itself after a restart, even in Off. The page says so before.
- With the boot lock on, a charger whose Nova is stopped does not charge after a restart. The page says so before.
- The hardware maximum can never be corrected: never below the installer maximum, and a confirmation.
- A wrong calibration falsifies the energy, load shedding and the controller's over-current check: no bound is set, as upstream; the page warns and shows the value read back (design D6).
- `safety-reviewer` pass required before implementation (done 2026-12-27, twice; once more for D12 and D13) and before archiving.

## Impact

`rapi`, `evse-core`, `api`, `web-ui`, `tools/nova-rapi-relay`, guides. API v1 additive. Image size to record.
