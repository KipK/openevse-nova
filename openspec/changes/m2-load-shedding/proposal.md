# Proposal: m2-load-shedding

## Why

A charge can trip the house supply when the rest of the house draws a lot. `m2-mqtt-client` brings raw grid readings into RAM, but nothing uses them yet. This change validates them and caps the charging current with them (plan M2 items 1 and 2), under the conditions set in `m2-mqtt-client` design, "Conditions for `m2-meter-input` and shedding". (owner) marks decisions of the explore session, 2026-12-21.

## What Changes

- **Grid measurement.** Extends the pure layer created by `m2-grid-voltage` to power and currents: plausibility, live or retained, age of the newest live reading, reset at each settings change. A second source (API, M3) can plug in unchanged (owner).
- **Freshness (owner).** No meter-specific rule. One setting, the **maximum refresh delay** (s). A configured input without a live reading within it triggers the **fallback**: **stop** (default) or 6 A, the user's choice. The user provides any margin; Nova adds none.
- **Limits (owner).**
  - **Power limit** of the subscription. An optional MQTT topic lowers it dynamically: min(configured, dynamic); it may be retained, never expires, and its absence leaves the configured limit.
  - **Current limit per phase** (A), one setting for single- and three-phase.
  - A limit is active when its value and topic(s) are set; the cap is the minimum of the active limits.
  - A single-phase charger uses the L1 slot only, labelled "the phase the charger is on". No extra setting (owner).
- **Voltage (owner).** Shedding converts power to current with the effective voltage of `m2-grid-voltage` (prerequisite): the measured voltage when live, fresh and plausible, else the nominal one, never the fallback.
- **Asymmetric response (owner).** Decreases apply at once. Increases pass an optional **rise filter** (s): the cap rises only to what the headroom allowed for the whole filter time. The cap is recomputed at every reading.
- **Resolver.** A `LoadShedding` cap and a shedding gate, with reasons.
- **MQTT.** A sixth topic for the dynamic limit; new `mqtt` record version.
- **Settings.** The shedding settings go in the installer record (v3), a required kind (owner, 2026-12-21).
- **API, UI, docs.** Installer shedding resource; state shows the cap, its inputs with age, an active fallback. UI and user documentation written for non-technical users (owner).

## Out of scope

- Grid input over the HTTP API (M3, with the integration's long-lived token).
- Solar divert, scheduled mode, boost, session limits.
- Detecting a single-phase vehicle on a three-phase charger.
- Rules tied to one meter model or country.

## Safety impact

Shedding is a hard current cap fed by untrusted network data. Risks: stale or replayed readings raising the current, a silent broken chain, mixed live and retained inputs. Mitigations: the `m2-mqtt-client` conditions (S3 on the output, S5 at boot, N1 before a rise, reset on settings change, readings built only by the hand-off), stop as default fallback, immediate decreases. With the ESP32 dead, the controller stays at or below its heartbeat fallback current. `safety-reviewer` gates the design.

## Capabilities

### New Capabilities
- `load-shedding`: limits, cap, fallback, rise filter, reasons.

### Modified Capabilities
- `grid-measurement` (created by `m2-grid-voltage`): power, currents, dynamic power limit, freshness.
- `mqtt`: dynamic power-limit topic.
- `config`: `shedding` record; `mqtt` record version.
- `charge-constraints`: `LoadShedding` cap and shedding gate.
- `local-api`: installer shedding resource, state fields.
- `web-ui`: shedding settings and state.
