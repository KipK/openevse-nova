# Proposal

## Why

Installers need a way to save Nova settings before an update or board replacement and restore them without retyping a schedule, source names and energy policies. A copied file must never carry the authority to commission a circuit, unlock a charger or log in to a service.

## What Changes

- Add a versioned JSON download and restore on Access, in English and French. Require a live installer session for both.
- Save the permanent limit, schedule, shedding, solar, measurement and vehicle sources, wake options, light and display settings. Check the target circuit against the file.
- Validate the complete file before writing. Restore only on an unplugged, commissioned charger in Off. Persist a charge inhibit across interrupted writes until the installer repeats the restore or resets the unit.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `local-api` — `GET` and `PUT /api/v1/installer/backup`, document format and a route-specific upload bound.
- `api-auth` — the single cross-page resource accessible only from Access, after `m3-http-inputs`.
- `config` — consistent snapshots, ordered restore, recovery after interruption.
- `web-ui` — download, review, confirm, recovery instructions and result.

## Safety impact

Restoring different sources or shedding settings changes the protection of the installation. Keep the target credentials, access controls and circuit settings. Require deliberate review and a separate action to leave Off. Never reuse live readings across a restore. Require design and safety reviews before implementation.

## Out of scope

Raw NVS copies, upstream file parsing, history, energy counters, active charge state, credentials, network and broker setup, badge data, access rules, controller settings, remote backups, signed files and TLS. The migration guide can map settings into this format separately.

## Impact

`config`, `api`, firmware, web UI, OpenAPI, guides, fixtures and tests. Depends on the merged HTTP input and reader changes. Coordinate reset admission with `m4-physical-recovery`. Keep flash and heap within existing gates.
