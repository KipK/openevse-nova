## Why

In two rare cases a user pause ends although nobody asked for the charge, which then goes on within the allowed current. Both were found by the safety review of `f65dba35` and reproduced by L1 tests; neither was seen on a unit.

1. A resync that is not one of a link cut (a handled controller reboot, an installer command) stops distrusting wakes at the first reading, even one taken before its end. If the controller then restarts unseen without its boot lock, the `$GS` that ends the resync shows it awake, and Nova takes that for a press.
2. Whether the controller has a button is known per sync generation. From each sync until `$FF B 0` is refused twice again, or until the next sync when the answers are lost, a wake by the controller itself counts as a press, against "No local wake without a button".

## What Changes

- Every resync distrusts a wake until a reading taken with the link synced.
- A wake ends a user pause only on a controller known to keep its button.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `charge-control`: which wakes end a user pause.

## Impact

`crates/evse-core` (`charger/run_state.rs`, `charger/mod.rs`, tests). No change of the RAPI link, the API, the web UI or a stored record. Safety review needed: pause ownership.
