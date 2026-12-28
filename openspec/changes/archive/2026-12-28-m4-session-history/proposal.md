# Proposal

## Why

The Charge screen shows one session, until the next plug-in. A driver who comes back later cannot see when they plugged in, how long the vehicle charged and how much energy it took. The History tab exists and is empty.

## What Changes

- The History tab lists the last 50 charging sessions, newest first: date of plug-in, charging time without the pauses, energy.
- A session enters the list when the vehicle is unplugged, if it took at least 100 Wh. This leaves out a faulty plug that seems to connect and disconnect.
- The list is kept across restarts and updates, in 8 KiB of the data partition that Nova does not use yet.
- `GET /api/v1/history` gives the whole list in one short answer, to anyone on the local network, like the state.
- Only a factory reset clears the list. The reset of the energy counter leaves it alone.

## Decisions of the owner (2026-12-28)

- The first version of this proposal (`8596d75d`) was simplified: no generations, checkpoints, quarantine, write quota or pages, and no proof required before the first write. Nova already writes flash during a charge under a tested rule, and the history follows that rule.
- 100 Wh minimum. Date of plug-in and charging time. Read without a password, cleared only by a factory reset.

## Out of scope

Graphs, costs, export, MQTT and Home Assistant history, the vehicle or badge of a session (the stored row keeps room for one), deletion of one session, a chosen length, sessions Nova did not see.

## Capabilities

### New Capabilities

- `session-history`: which sessions are kept, where, what survives a restart, a power cut or a fault, and what a factory reset clears.

### Modified Capabilities

- `local-api`: the history resource.
- `web-ui`: the History tab.
- `config`: the factory reset also erases the history.

## Safety impact

The history only reads the meter. No charge, pause, limit or command depends on it, and a failure of its storage loses rows, nothing else. Its flash calls go through the one flash owner, after every setting that waits, one row per turn, so an Off is always stored first. Anyone on the local network can read when the vehicle charges; the guides say so.

## Impact

`evse-core` (what a closed session held), `config` (the list), `nvs-map` (its place and format), `api`, the ESP32 firmware, the web UI, `api/openapi.yaml` and both user guides. No change of the partition table, RAPI or controller.
