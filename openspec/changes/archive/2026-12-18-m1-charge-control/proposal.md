# Proposal

## Why

`m1-rapi-link-and-constraints` delivered the link and the resolver, but nothing yet owns the charger: the snapshot→resolver glue lives in a test, no commands or events exist, and the link resumes a controller found sleeping at every resync, undoing a local stop (safety review F3). Plan M1 items 2, 4 and 5 need this core before the API, UI and config changes can start.

## What Changes

- Add a sans-IO `Charger` in `evse-core` that owns the RAPI link: canonical state with integer units, snapshot→resolver mapping, target recomputed after every input and at ≥ 1 Hz, tagged with the sync generation.
- Typed commands (set mode Normal/Off, permanent/temporary limit, clear temporary, pause, resume), accepted or refused with a reason.
- A bounded event stream with sequence numbers for the future API/WebSocket; settings carry a revision in the state for persistence.
- Run-state ownership: Nova resumes (`$FE` or boot-lock release) only what it paused itself, or on a user resume; an autonomous controller stop (or a sleeping controller found at Nova start) is respected until then. Automatic resumes wait for a dwell; pauses never wait.
- Nova owns the controller button (`$FF B 0`, read-verified): a short press pauses or resumes in Normal.
- Temporary limit with an absolute end time; after a restart it never silently rises or extends.
- `rapi-link` changes: a run target carries a start policy (hold / unlock / wake) gating `$SB` and `$FE` (closes F3); the last `$FS`/`$FE` and its outcome are exposed in the snapshot; the next command is chosen when the frame is taken; `$GS` is re-read before `$FS` on a stale state.

## Capabilities

### New Capabilities
- `charge-control`: canonical charger state, commands and their validation, modes Normal/Off, user limit lifecycle, run-state ownership and resume policy, event stream.

### Modified Capabilities
- `rapi-link`: "Run state reconciliation", "Boot lock is released last", "Controller reboot is handled immediately" (a pause target is re-sent as `$FS` then `$SC 6 V`), "Link output invariants" modified; four requirements added. The capability is still in flight in `m1-rapi-link-and-constraints`, which must be archived first.

## Out of scope

- NVS/config storage, installer configuration editing, PIN/auth, the `InstallerCommand` follow-up.
- HTTP/WS/MQTT transports, serialisation format, UI, LCD, long-press gestures, SNTP (config/network change).
- Modes Solar/Scheduled, Boost, energy management, RFID, OCPP.
- Firmware runtime glue (Embassy tasks, channels, watchdog).

Boundary types only: `ChargerConfig`, `UserSettings` (persisted later), `Command`/`Event`/`ChargerState` (serialised later): plain fixed-size data, no serde, no allocator.

## Safety impact

This change decides when Nova asks the controller to charge.

- Never a run target above the resolver's permitted current; recomputed after every controller input.
- Mode Off ⇒ pause target in the call that accepts it; `$FS` is the next control frame (≤ 2000 ms while synced, after the end of a controller fault).
- Stale or unknown data ⇒ resolver safe values, status "unknown", and no resume.
- Nova never starts charging (`$FE` or `$SB`) as a side effect of its own restart, a resync, a link recovery or a controller reboot after a stop.
- L1 (proptest) and L2 (relay + simulator); local-stop states, `$FE` after `$SB` and Off timing need L3. `safety-reviewer` approves design and diff.

## Impact

- `crates/evse-core`: new `charger` module; depends on `rapi` and `heapless` (already in the workspace); `constraints` stays transport-free.
- `crates/rapi::link`: `Start` policy, `run_command` snapshot level, lazy command selection with `poll_transmit(now_ms)`. New L2 script beside `tests/l2/link_host.sh`.
