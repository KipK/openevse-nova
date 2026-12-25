# Proposal: m2-session-limits

## Why

Users want a charge that stops by itself after 2 h or 10 kWh (plan M2 item 4). Nova already counts both; nothing uses them to stop. (owner) marks owner decisions of 2026-12-24.

## What Changes

- **One session limit at a time (owner):** a charging time or an energy. It counts from the moment it is set, or from plug-in when it is set before. Only time spent charging counts, not pauses.
- **Limit reached:** Nova pauses the charge. A new permission gate, "session limit reached", stays closed until the limit ends.
- **What ends it (owner):** unplugging, always. Removing it or setting another one. Once reached, also a resume, a press on the charger's button, or leaving mode Off.
- **It survives a restart (owner),** at most 5 min of charging behind. A reached limit stays reached.
- **A waiting controller leaves its boot lock.** After a power cut a locked one does not look at the car: Nova would never see it leave.
- **UI:** progress, time or energy left, "limit reached" and "Resume without limit" on the Charge screen; the third choice of the limit dialog, planned until now, becomes real.
- **Two older defects fixed,** found by the tests and reviews of this change, both on `main`: the current sent again after a controller reboot could stay above a cap lowered since (1.10); a charge could start at the controller's stored maximum when it had come back unseen (1.12, 1.13, design D4c). The current is now set again right before every start.
- **Free for everyone on the network (owner),** like pause and resume.
- **Docs:** user guides and one help text, English and French.

## Out of scope

- Schedule, Boost and the kWh goal since plug-in (`m2-schedule-boost`, which follows).
- A limit applied by itself to every session.
- A limit on the car's battery level, MQTT and Home Assistant commands (M3).

## Prerequisites

`m2-solar-divert` and `m2-session-after-reload` archived: this change modifies requirements that they modify.

## Safety impact

The limit only closes a gate: it never raises a current, and it is a convenience, not a protection. Risks: a gate that never reopens (the next car does not charge), a charge that starts by itself when the limit ends, a resume that ends a stop that is not Nova's, a boot lock released too early, an Off that reaches flash late (record format), wear. Mitigations: any unplug seen ends the limit; existing resume rules; the lock is released only while the controller sleeps and Nova only waits; an Off never waits for a new format; writes coalesced. `safety-reviewer` gates design and diff.

## Capabilities

### New Capabilities
- `session-limits`: setting, counting, reaching, ending and restoring a session limit.

### Modified Capabilities
- `charge-constraints`: the gate "session limit reached".
- `charge-control`: a resume with a reached limit; the limit among the user settings; the boot lock during a pause.
- `rapi-link`: release of the boot lock of a sleeping controller; the current set again before every start; a re-send after a reboot.
- `solar-divert`: that release is not a start.
- `firmware-update`: an unconfirmed image may write an older record format.
- `config`: the limit in the user record.
- `api-auth`: the session limit commands are open like the other charge commands.
- `local-api`: two commands, one state field, one gate name.
- `web-ui`: setting and following the limit; the main action once it is reached.

## Impact

Crates `rapi`, `evse-core`, `config`, `api`; `firmware/esp32` (glue); `web-ui`; `tools/nova-nvs`; `tests/l2`; `docs/`; `api/openapi.yaml`. No new dependency.
