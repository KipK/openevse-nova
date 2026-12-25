## Why

A new link starts its sequence ids at 1. When Nova restarts while the controller is still in its boot, the controller holds the frames of the old link and answers them seconds later. Those late answers carry ids that the new link uses again. A late refusal is then taken as the refusal of another command. The random test `scenario_random_voltage_sequences` found it on 2026-12-25 (note at the end of the archived `m2-schedule-boost/tasks.md`): the late `$NK :07` of an old `$SV` answered the seventh `$GV` of the new link. The link then says "unsupported controller" and stays there until an `$AB` or a restart of Nova, so no charge starts. A late refusal taken for `$GY` would mark the heartbeat unavailable for the whole controller boot, which blocks the charge too.

It is rare and safe (the charge is blocked, nothing is raised), but nothing ends it, and the test can fail by chance.

## What Changes

- During a resync, one `$NK` to `$GV`, `$GY`, `$SY`, `$GE`, `$GC` or `$GS` is no longer final: the command is sent once more with a new id, and only a second refusal in a row counts.
- A controller reported unsupported is checked again every 30 s by a full resync, instead of waiting for an `$AB`. It stays reported unsupported until that resync ends.
- The seed found goes in the regression file.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `rapi-link`: when a refusal is final during a resync; how the link leaves "unsupported controller".

## Impact

`crates/rapi` (link state machine and tests). No new command, no change of API, of the web UI or of a stored record. Safety review needed: RAPI.
