# Proposal: m2-solar-divert

## Why

A home with solar panels often exports power while the car waits, then buys it back at night. Nova already receives the signed grid power, so it can charge the car with the surplus (plan M2 item 3). (owner) marks owner decisions, 2026-12-22 and 23.

## What Changes

- **An option (owner).** Off by default. While off, the UI shows only its switch, and the mode cannot be chosen.
- **Mode Solar**, beside Normal and Off, persisted like them.
- **Reference (owner).** Grid surplus by default, or "solar power for the car", used as received: the production, or, for zero-export homes, a power worked out by the home automation.
- **Solar cap.** In mode Solar only, in whole amps, min-combined with every other cap.
- **Accepted grid power (owner).** In W, 0 by default: bought only to reach the 6 A minimum. Above 6 A the car takes the sun alone.
- **Clouds and missing values (owner).** Charging holds at 6 A for a set time, 5 min by default, 0 for none, then pauses. It restarts by itself after 60 s of steady surplus.
- **Resume without sun.** Resume, the button and Off to Solar are accepted: charging starts with the sun.
- **Home battery (owner),** with the grid reference: none, battery first, or car first. Car first counts what the battery takes as surplus. Battery first leaves a steady 200 W export, so that the battery keeps priority.
- **UI and docs.** What decides the current, sign check, help, guide.

## Out of scope

- Finding the spare power of a zero-export inverter by trial starts.
- Battery state of charge, and any command to the battery.
- Boost, schedules, session limits, phase switching.
- A minimum current of the car (owner: a later change).
- Measurements over the HTTP API, Home Assistant entities (M3).

## Prerequisites

`m2-measurements-page`: two more rows. `m2-online-help`: "?" help.

## Safety impact

The solar cap only lowers the current; it is not a protection. Risks: wrong values buying grid power, relay cycles, a mode change ending a stop that is not Nova's, a regression in load shedding (shared code). A charge can start hours after a resume. Mitigations: min-combination, one bounded hold, filtered start, existing resume rules, load shedding suite unchanged. `safety-reviewer` gates design and diff.

## Capabilities

### New Capabilities
- `solar-divert`: reference, solar cap, start, hold and pause, battery priority, reasons.

### Modified Capabilities
- `charge-constraints`: solar cap.
- `charge-control`: mode Solar in the rules for mode Normal, resume without sun.
- `load-shedding`: restart after a stop, in mode Solar.
- `grid-measurement`: battery power, solar power for the car.
- `mqtt`: the same two quantities.
- `config`: solar settings, mode value, two topics.
- `local-api`: mode value, solar resource, state fields, texts too long.
- `web-ui`: mode choice, solar page and banners, size budget.
- `http-server`: UI size budget.

## Impact

Crates `evse-core`, `config`, `api`; `firmware/esp32` (glue); `web-ui`; `tools/nova-nvs`; `tests/l2`; `docs/`; `api/openapi.yaml`. No new dependency.
