## Why

Two rules contradict each other. `charge-control` forbids asking for more than the permitted current, controller reboots included; `rapi-link` re-sends the target in force as soon as Nova learns of a reboot. When a cap falls in that same turn, Nova sends the old target first: `$SC 32 V` while its permitted current is already 0 or 20 A. The right value follows in the same resync, but if a frame of that resync is lost, a vehicle that is charging keeps 32 A longer than it needs to: 2 s per lost frame, or until the controller's heartbeat fallback if the link goes down.

Found on 2026-12-26 while diagnosing a random test (`901a35dc`). Until now it was an accepted exception (code review 3.13 of `m2-load-shedding`).

## What Changes

- After a controller reboot, the re-sent `$SC` is at most the permitted current of the moment, and never under 6 A (the lowest value of `$SC`; a pause follows as today).
- The exception goes away in the tests: every `$SC` obeys the caps of the turn that sends it.
- Nothing else changes: order of the frames, pause, POST failure, link down, retries.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `rapi-link`: a new requirement bounds the run current re-sent after a reboot; "Controller reboot is handled immediately" refers to it.
- `charge-control`: "Never above the permitted current" names its one exception, `$SC 6 V` before a pause.

## Impact

- `crates/rapi/src/link/mod.rs`: the choice of the re-send (`pick`), a few lines.
- Tests: two tests of `evse-core` that expect `SC 32 V` first, and the exception in `charger_support`.
- No change to the API, the stored settings, the web UI or the image size worth measuring.
