# Proposal: m2-measurements-page

## Why

The MQTT page mixes the broker connection with six measurement topics, and solar divert adds more. The owner finds this unreadable (2026-12-23). The same measurements will also come over the HTTP API (M3), so they do not belong to the MQTT page.

## What Changes

- **New settings page Measurements (owner).** One row per measurement: what it is for (load shedding, energy count), its MQTT topic, its live value with its age, or what is wrong with it.
- **Only useful rows show.** The rows that the enabled options and the phase count need come first; the others are folded, and stay reachable.
- **Sign made visible.** The grid power row says in words whether the house takes power from the grid or sends power to it.
- **MQTT page** keeps the broker connection, its status and the base topic only.
- **Load shedding page** links a missing measurement to this page, which marks its row as needed.
- **API.** The topics and readings leave the installer MQTT resource for an installer measurements resource. **BREAKING** for the unpublished API v1; `api_version` does not change.
- **Storage does not change.** The topics stay in the `mqtt` record behind the new page and resource: nothing to migrate, and an update or a return to the previous firmware loses nothing. Saving one page keeps the settings of the other. The design settles the room for the two topics of `m2-solar-divert`.
- **Documentation.** The meter recipe and the load shedding guide follow the new pages.

## Out of scope

- Sending measurements over the HTTP API (M3), which needs a long-lived token. The page and the resource must accept a second source per measurement later, without a new layout; no source choice shows while there is only one.
- New measurements: solar production and battery power come with `m2-solar-divert`.
- Any change to what load shedding, the energy count or the freshness rules do.

## Safety impact

The measurements feed load shedding, a hard current cap. Risks: one page erasing the topics or the broker settings of the other, a value taken from the wrong topic, or a save that leaves old readings in use. Mitigations: each save merges with the stored record in one write, tests of every topic from request to subscription, the existing rule that a settings change drops every reading, the load shedding suite with its assertions unchanged. `safety-reviewer` gates the design and the diff.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `web-ui`: Measurements section, reduced MQTT section, links from load shedding.
- `local-api`: installer measurements resource, reduced MQTT resource.
- `config`: the two parts of the MQTT settings, saved separately in one record.

## Impact

Crates `config`, `api`; `firmware/esp32` (glue); `web-ui`; `tests/l2`; `docs/`; `api/openapi.yaml`. `nvs-map` and the record format are untouched. No new dependency.
