## Why

Nova hides what the controller knows about its own health. The fault counters are never read. A safety check that is switched off only gives a passing event that the web UI does not show. When the controller lowers the current because it is hot, the user sees a slow charge with no reason. A fault shows as a bare number.

## What Changes

- Nova reads the fault counters of the controller (`$GF`): GFCI trips, missing ground, stuck relay.
- Status gets a "Charger health" panel, read only: the three counters and the state of each safety check.
- A lasting warning is shown while a safety check is off. **The GFCI self-test is the exception** (owner decision, 2026-12-26): a circuit that already has its own GFCI does not need it. It is shown as off, without a warning.
- When the controller lowers the current because of its temperature, the Charge screen says so, with the current applied. Home Assistant gets it through `warnings`.
- A controller version that starts with "D" (`D9.0.0.legacy`, a development build) is understood as generation 9. Today Nova shows the text correctly but treats the version as unknown.
- Every controller fault has a name in French and English, with its number.

## Out of scope

- Any thermal limit of Nova's own, or a setting for the thresholds: the controller keeps its protection (owner decision, 2026-12-26).
- Changing a check or resetting the counters: `m3-controller-installer-tools`.

## Capabilities

### New Capabilities

- `controller-health`: what Nova reports of the controller's safety checks, fault counters and thermal reduction.

### Modified Capabilities

- `rapi-link`: `$GF` joins the polls; the GFCI self-test leaves the prominent warnings.
- `rapi-protocol`: versions with a "D" prefix.
- `local-api`: health in `info`, thermal reduction and two warnings in the state.
- `web-ui`: health panel, thermal reduction on the Charge screen, fault names.

## Safety impact

Read only: one more poll (`$GF`), no new write to the controller, no change to a cap or a gate. The thermal reduction is a display. It never enters the permitted current, so a wrong guess cannot raise or lower a charge.

## Impact

`rapi` (poll, snapshot), `evse-core` (thermal rule), `api` (state, info, OpenAPI), `web-ui`, `tools/nova-rapi-relay` (`$GF`, throttling), guides. Additive in API v1. Image size to record.
