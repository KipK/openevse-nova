## Why

A local stop can be missed while the link comes back after a cut. Sequence: Nova holds the controller paused (0xFE), the link goes down, the controller is woken locally and its `$AT 03` is lost, the first probe is answered, then someone stops the charge on the charger before the resync ends. The `$AT FE` of that stop reaches Nova, but reads as "still asleep": 0xFE before, 0xFE after. While the link is down such a line latches an external stop; during the resync it does not. Nova then resumes over the stop once its own pause ends. Found by the safety review of `m2-rapi-late-replies` (Risks of its `design.md`), by reading; never seen on a unit.

A resync lasts well under a second, or one to a few seconds when a command is refused or gets no answer.

## What Changes

- An `$AT FE` received during the resync that follows a cut counts as one received while the link is down.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `charge-control`: until when a sleep reported after a cut is external.

## Impact

`crates/evse-core` (`charger/mod.rs`, a comment in `charger/run_state.rs`, tests). No change of the RAPI link, of the API, of the web UI or of a stored record. Safety review needed: external stops.
