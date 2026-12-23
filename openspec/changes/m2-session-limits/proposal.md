# Proposal: m2-session-limits

## Why

Users want a charge that stops by itself after 2 h or 10 kWh, without extra hardware (plan M2 item 4, owner decision of 2026-12-08). Nova already counts the energy and the charging time of a session; nothing uses them to stop. (owner) marks owner decisions of 2026-12-24.

## What Changes

- **One session limit at a time (owner):** a charging time or an energy. It counts from the moment it is set, or from plug-in when it is set before. Only time spent charging counts, not pauses.
- **Limit reached:** Nova pauses the charge. A new permission gate, "session limit reached", stays closed until the limit ends.
- **What ends it (owner):** unplugging, always. Removing it or setting another one. Once reached, also a resume, a press on the charger's button, or leaving mode Off.
- **It survives a restart (owner),** at most 5 min of charging behind. A reached limit stays reached.
- **UI:** progress, time or energy left, "limit reached" and "Resume without limit" on the Charge screen; the third choice of the limit dialog, planned until now, becomes real.
- **Free for everyone on the network (owner),** like pause and resume.
- **Docs:** user guides and one help text, English and French.

## Out of scope

- Schedule, Boost and the kWh goal since plug-in (`m2-schedule-boost`, which follows).
- A limit applied by itself to every session.
- A limit on the car's battery level: later, with Home Assistant.
- MQTT and Home Assistant commands (M3).
- The controller's own `$S3` and `$SH` limits: Nova does not use them.

## Prerequisites

`m2-solar-divert` and `m2-session-after-reload` archived: this change modifies requirements that they modify.

## Safety impact

The limit only closes a gate: it never raises a current, and it is a convenience, not a protection. Risks: a gate that never reopens (the next car does not charge), a charge that starts by itself when the limit ends, a resume that ends a stop that is not Nova's, an Off that reaches flash late because the user record changes format, wear. Mitigations: any unplug seen ends the limit; existing resume rules, dwell and minimum off time; an Off never waits for a new format; writes coalesced as today. `safety-reviewer` gates design and diff.

## Capabilities

### New Capabilities
- `session-limits`: setting, counting, reaching, ending and restoring a session limit.

### Modified Capabilities
- `charge-constraints`: the gate "session limit reached".
- `charge-control`: a resume with a reached limit; the limit among the user settings.
- `config`: the limit in the user record.
- `local-api`: two commands, one state field, one gate name.
- `web-ui`: setting and following the limit; the main action once it is reached.

## Impact

Crates `evse-core`, `config`, `api`; `firmware/esp32` (glue); `web-ui`; `tools/nova-nvs`; `tests/l2`; `docs/`; `api/openapi.yaml`. No new dependency.
