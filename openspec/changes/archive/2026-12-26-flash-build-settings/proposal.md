# Proposal

## Why

The classic ESP32 release image leaves 44,576 B under its gate (1,378,288 B at `ad665f1c`), and M3/M4 features still have to fit. Part of the image can never be used: Debug and Trace log records that the fixed Info level always drops, and panic file names and line numbers that the classic ESP32 never prints.

## What Changes

- Debug and Trace log records are removed at compile time, in every image built with the release profile (`release`, `test`, `emu`, both chips). Info, Warn and Error records do not change.
- Images for the classic ESP32 no longer carry the source location of panics. ESP32-S3 images are left as they are: they never ship, so there is nothing to gain.
- The firmware README says both, and how to get Debug records back for a local investigation.

Measured on `release esp32`, build only [L1]:

| Build | Image (B) | Gain (B) | Headroom (B) |
|---|---:|---:|---:|
| `ad665f1c` | 1,378,288 | | 44,576 |
| + log filter | 1,346,640 | 31,648 | 76,224 |
| + no panic location | 1,340,032 | 6,608 | 82,832 |

## Out of scope

- The size gates: the release gate stays at 1,422,864 B and the TLS reserve at 150,000 B.
- The mDNS responder, and the HTTP, JSON and `config_task` code: later changes, measured again from the image this one gives.
- Moving the web UI to the file partition: dropped for now by the owner (2026-12-26). On 4 MB boards the partition (131,072 B) cannot hold two versions of the UI (about 111,650 B each) for a rollback.
- The standard library's `optimize_for_size` feature: 1,360 B, with an unmeasured cost in speed.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

None. No behaviour in the specs changes: the records removed were never output, and a panic still restarts the unit (`firmware-runtime`, "Supervision restarts a hung or crashed firmware"). The change sets `skip_specs: true`.

## Impact

- `firmware/esp32/Cargo.toml`: one feature on the `log` dependency.
- `firmware/esp32/build.sh`: one compiler flag for the `esp32` chip.
- `firmware/esp32/README.md`: "Console and panics".
- No new dependency; no change to the API, stored settings, RAPI, charging current or authorization.
