# Proposal

## Why

The manual tests already stress the flash, HTTP and MQTT separately. They do not tell us whether the same boot still charges correctly after repeated broker outages, stale HTTP readings and WebSocket reconnects, or whether the measurements came from the image we intend to release.

## What Changes

- Give the host and emulator suites one reproducible endurance profile and a verdict tied to the exact images and test inputs.
- Reuse the existing manual flood, wear and churn tests. Add a week on a virtual clock and one continuous hour under mixed traffic on the emulator. Keep long runs out of CI.
- Record the owner's separate observation of a classic ESP32 test charger over a day. Keep hardware evidence distinct from virtual time and emulation.

## Capabilities

### New Capabilities

- `endurance-testing` defines the workload, evidence and verdict of a Nova endurance run.

### Modified Capabilities

None.

## Safety impact

The checks observe charging limits, freshness, recovery, heartbeat and flash activity. They change no authorization, command path, watchdog, current or persistence rule. Fault injection stays on isolated fixtures. A failure goes to a separate change with its trace.

## Out of scope

No production telemetry, changes to firmware budgets, flash lifetime projection, automatic hardware runs or real-vehicle qualification. The latter remains in `v1-real-charger-validation`.

## Impact

Host tests of `evse-core`, the Python harness and runbook in `tests/l2/`, and an owner checklist. Use the integrated versions of HTTP inputs, the reader guard, physical recovery and configuration backup for the final run.
