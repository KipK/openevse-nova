# Proposal: m2-schedule-boost

## Why

Cheap electricity comes at fixed hours, and sometimes the car must charge now whatever the plan (plan M2 item 4). Charging now costs a mode change to undo later. (owner) marks owner decisions of 2026-12-24.

## What Changes

- **An option, off by default:** up to 6 slots with days of the week, to the minute. A slot may cross midnight.
- **Mode Scheduled,** beside Normal, Solar and Off. In a slot Nova charges as in Normal; at its end it stops on time, and goes on at the next slot (owner).
- **Sun outside the slots (owner):** optional, when solar charging is on: the solar rules then decide.
- **Goal (owner):** optional kWh since plug-in, sun included. Once reached, the slots add nothing more.
- **Time zone (owner):** the browser proposes its own, another can be chosen, and the page shows the charger's time. Summer time follows by itself. The time server setting exists and does not change.
- **Time unknown after a power cut (owner):** Nova waits for it and says so.
- **Boost (owner):** "charge now", for a time or until unplug, in modes Solar and Scheduled. It passes over the sun, the slots and the goal only. Lost at a restart.
- **Vocabulary:** what specs and code call "a boost", a temporary limit above the permanent one, becomes a "raising temporary limit".
- **Free for everyone on the network (owner).** Docs and help in English and French.

## Out of scope

- A current per slot, dates and holidays, prices, a random start.
- A Boost from the charger's button.
- A target "ready at 7:00" or a battery level: later, with Home Assistant.
- MQTT and Home Assistant (M3).

## Prerequisites

`m2-solar-divert` archived, `m2-session-limits` built (session count, reached limit).

## Safety impact

Slots and Boost only open or close a permission; no current rises above another cap. Risks: a charge that starts hours after the last action, a resume that ends a stop that is not Nova's, wrong hours, relay cycles at slot edges, Off stored late, a regression in mode Solar (shared code). Mitigations: AND-ed gates, existing resume rules and minimum off time, slots judged by the present time, mode Solar suite unchanged. `safety-reviewer` gates design and diff.

## Capabilities

### New Capabilities
- `charge-schedule`: slots, mode Scheduled, sun outside the slots, goal.
- `boost`: starting, running and ending a Boost.

### Modified Capabilities
- `wall-clock`: local time from a stored time zone, slots without a known time.
- `charge-constraints`: the gate "waiting for the schedule", when the solar cap exists.
- `charge-control`: mode Scheduled in the rules for Normal and Solar, vocabulary.
- `solar-divert`: a running charge handed to the sun by the clock.
- `session-limits`: Boost ends a reached limit.
- `config`: schedule and time zone in the user record.
- `local-api`: schedule resource, Boost commands, state fields.
- `web-ui`: schedule page, Boost, fourth mode, texts.
- `load-shedding`: the restart after a shedding stop, wherever the sun decides.
- `api-auth`: the schedule and Boost need no credential.

## Impact

Crates `evse-core`, `config`, `api`; `firmware/esp32` (glue); `web-ui`; `tools/nova-nvs`; `tests/l2`; `docs/`; `api/openapi.yaml`. No new dependency.
