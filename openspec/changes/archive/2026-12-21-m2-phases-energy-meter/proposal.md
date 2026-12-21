# Proposal: m2-phases-energy-meter

## Why

The controller has one current sensor, no voltmeter and no phase awareness. On a three-phase charger, both its `$GU` energy and Nova's V × I power estimate are therefore wrong by a factor of three. M2 power limits need a correct total power. As the first M2 step (owner decisions 2026-12-18), Nova gets a single/three-phase installer setting and its own energy meter.

## What Changes

- New installer setting `phases` (1 or 3) in `installer/limits`, applied without a restart:
  - required at commissioning; the UI preselects single-phase;
  - an installer record stored before this change reads as single-phase.
  - Assumption written into the spec: the vehicle uses every phase of the charger, with a balanced load. Current limits stay per phase.
- Nova computes power (`V × I × phases`), session energy, session charge time and total energy. Inputs are the `$GG` current and the configured nominal voltage.
- A new `energy` record in `nvs`:
  - saved every 5 min while charging, and at unplug, planned restart, reset or import;
  - a power cut loses at most 5 min of energy.
- The session resets at plug-in only. Energy delivered while Nova is down is not counted.
- **BREAKING (unpublished v1, `api_version` unchanged):**
  - the state's `energy` object and `measurements.power_w` replace `session_energy_wh`, `lifetime_energy_wh` and `charge_time_s`;
  - the `$GU` poll is removed.
- Installer actions:
  - meter reset;
  - an import that replaces the total with the controller's `$GU` total × phases plus the open session, allowed on first use and after a reset.
- Factory reset also erases the energy record. No downgrade below this change is supported (owner, development phase).
- Supersedes plan M2 item 6, bullet 2 ("energy read from the controller").

## Out of scope

- External measurements and voltage.
- Power limits, shedding and divert.
- Daily or monthly totals and history.
- MQTT and Home Assistant publication.
- Importing upstream `emeter.json`.
- Phase switching.

## Capabilities

### New Capabilities
- `energy-meter`: power, session energy, session charge time and total energy computed by Nova; session boundaries; saving and restoring; reset and import.

### Modified Capabilities
- `config`: the `phases` setting and its migration; the energy record in the factory reset.
- `local-api`: `energy` and `power_w` in the state; `phases` in `installer/limits`; the meter reset and import routes.
- `rapi-link`: `$GU` leaves the polling schedule and the snapshot; a one-off energy read for the import; an `$AT` showing the boot lock again is reboot evidence (fix found by the run-state proptest during this change).
- `charge-control`: an `$AT FE` that shows the boot lock again is an external stop, even with Nova's `$FS` unsettled (same fix).
- `web-ui`: the phase choice at commissioning and in Installer; Nova's figures; the reset and the import.

## Impact

- Crates `evse-core`, `config`, `nvs-map`, `rapi`, `api` (and `api/openapi.yaml`), `tools/nova-nvs`, firmware glue; `web-ui`; L2 scenarios.
- `v1-real-charger-validation` task 3.2 (controller `charge_time_s`) no longer applies.

## Safety impact

- Caps, gates and current targets are unchanged. Meter values never reach the constraint resolver.
- Energy saves are the lowest-priority write, behind Off.
- `phases` will drive future power limits, where a wrong value allows up to 3× the power. It is therefore required at commissioning. Its only default covers records written before this change (bench units only), is reported as defaulted, and must count as 3 phases for future power limits.
