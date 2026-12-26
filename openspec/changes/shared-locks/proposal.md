## Why

The entry and the exit of a critical section, and the checks of `with_config`, `read_config` and `with_auth`, are inlined at every use: the same instructions are in the image dozens of times. A probe (`probe/http-json-size`, `release esp32`, 2026-12-26) measured 11,392 B less when each exists once, with five steps of `config_task` out of line.

## What Changes

- The mutexes and signals of the firmware crate use a raw mutex of our own, the same critical section as `embassy-sync`'s with its entry and exit out of line (3,536 B).
- `with_config`, `read_config` and `with_auth` share one function each for the lock and its check (5,536 B).
- Five functions with one caller stay out of `config_task`: `poll_write`, `done`, `next_op`, `deliver`, `observe` (2,320 B).
- No behaviour change: same locks, same scope, same order.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

None (`skip_specs`): no requirement changes.

## Impact

- `firmware/esp32/src/raw_lock.rs` (new, `unsafe`: it implements `RawMutex`), the import line of the modules that own a lock, `logger.rs` which names the type by its full path, `auth.rs`, `config_task.rs`, `crates/config/src/manager.rs` (attributes only).
- Every lock takes two calls more. Locks held by dependencies (embassy, esp-hal, esp-radio) are not touched.
- Comes after `shared-json-codec`: its size is the reference.
