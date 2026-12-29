## Why

Nova needs a controller of version 8.2.3 or later (owner, 2026-12-29). The README and the guides say so, the page does not. With an older controller, a user sees at most "Controller heartbeat unavailable" and cannot know that an update of the controller is the remedy.

What an older controller lacks, read in the sources of `open_evse` (standard builds, not run):

| Version | Missing | Effect |
|---|---|---|
| 8.2.0 and older | heartbeat (`HEARTBEAT_SUPERVISION` commented out) | Nova keeps its gate closed: no charge |
| 8.2.1 and older | boot lock (`BOOTLOCK`, `$SB`) | after a restart, a plugged-in car can charge before Nova applies its limits, a badge, a schedule |

## What Changes

- **Settings** > **Charger status**, under Warnings: "Controller too old (7.1.3): 8.2.3 or later needed", with a "?" that explains the two effects.
- The help text, and the same facts in the installation guide and the README.

## Out of scope

- A new gate or a new API field: the page already knows the version. Nova charges or not as before.
- The Charge screen (owner: in the settings).

## Capabilities

### Modified Capabilities

- `web-ui`: a warning for an old controller.

## Safety impact

None: display only.

## Impact

`web-ui`, `docs/help`, the installation guide, the README.
