# Proposal

## Why

Charge shows one session until the next plug-in. A driver who returns later needs to see when they plugged in, how long they charged and how much energy Nova counted.

## What Changes

- Fill the existing History tab with the newest 50 completed sessions of at least 100 Wh, latest first. Keep the live meter unchanged even for shorter charges.
- Keep one summary per qualifying session across restarts and Nova updates. Carry unknown dates explicitly. Use integer UTC seconds, charging seconds and Wh so a later UI can plot sessions without new flash samples.
- Serve small pages from RAM and announce changes on the existing state stream. Show when history is incomplete or still volatile.
- Allow the same local readers as Charge. Only the existing confirmed installer factory reset clears history. A meter reset leaves previous sessions intact.
- Document the limits and privacy implications in both user guides.

## Capabilities

### New Capabilities

- `session-history` — Select, retain and recover useful session summaries independently of control.

### Modified Capabilities

- `config` — Carry a small history checkpoint on existing meter writes and invalidate it on factory reset.
- `local-api` — Expose bounded session pages and a change counter.
- `web-ui` — Replace the History placeholder with an English and French session list.

## Safety impact

History observes the meter. No charge, pause, Off, limit, recovery or restart waits for history. A storage fault costs history only. Runtime flash stalls both layouts, so persistence requires evidence of control isolation before release. Unproven operations stay disabled.

## Impact

Work spans `evse-core`, `config`, `nvs-map`, `api`, ESP32 storage and HTTP glue, OpenAPI, Svelte and documentation. Reserve 8 KiB of the existing data partition. No partition table or controller change.

## Out of scope

Graphs, power traces, costs, exports, cloud or MQTT history, vehicle identifiers, configurable retention, individual deletion, a separate clear action, billing accuracy and recovery of unobserved energy.
