## Why

After a long pause, some vehicles do not start again when the current is offered: they have fallen asleep. The upstream firmware has an option for them: during a pause it switches the charger off for the vehicle ("disabled") instead of letting it sleep. Coming back from "disabled" wakes some of these vehicles.

Keeping the charger off for the whole pause costs too much (design, D1): Nova would no longer see the vehicle leave or arrive. This change keeps only the useful part, a short switch-off just before the restart.

## What Changes

- An option, **off by default**, on the Vehicle page: "Wake the vehicle before charging".
- With it, Nova pauses exactly as today. When it is about to start again a vehicle that stayed connected, it switches the charger off for 5 s (`$FD`), then starts it (`$FE`) as today.
- If Nova stops during these 5 s, it brings the charger back to an ordinary pause when it starts, and a user can resume.

## Out of scope

- A charger switched off for the whole pause, as upstream does.
- Turning the option on by itself for a vehicle.
- Any change while the option is off. A controller that something else disabled is left alone, as today.

## Capabilities

### New Capabilities

- `vehicle-wake`: the option, the short switch-off, what cancels it, and what is shown meanwhile.

### Modified Capabilities

- `rapi-link`: `$FD` becomes possible, under strict conditions.
- `charge-control`: the 5 s are a resume in progress, not "disabled".
- `local-api`: the option.
- `web-ui`: the option.

## Safety impact

This touches the resume, a sensitive part of Nova. The pause does not change.

- `$FD` opens a closed relay at once, under load. It is sent only right after a reading that shows the controller asleep with its relay open.
- `$FE` keeps every rule of today: gates, minimum off time, current set again just before.
- A charger must not stay off by accident: every way out of the 5 s ends in a charge or in an ordinary pause (design, "Failure modes").
- `safety-reviewer` before the implementation and on the diff.

## Impact

`rapi` (one command, reconciliation), `evse-core` (start of Nova, status), `config`, `api`, `web-ui`, guides. Nothing starts before the test with a vehicle (task 0.1).
