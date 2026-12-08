---
name: nova-rust
description: Rust conventions for openevse-nova crates — no_std domain boundaries, units, time, errors, testing style, dependency policy. Use when writing or reviewing Rust code in this repo.
user-invocable: false
---
# Nova Rust conventions

## Crate boundaries
- Host-testable crates (`evse-core`, `rapi`, `energy-manager`, `config`, API types) are `#![no_std]` with `extern crate alloc`. They must not depend on `esp-idf-*`, `std::time`, threads or I/O.
- The only crate that touches ESP-IDF is `firmware/esp32`, together with its board modules. It adapts I/O to the domain through small traits that live in the domain crates and are defined only when there are two real implementations (hardware and test).
- Create a new crate only when a boundary is real (the spec §15 tree is a target, not a to-do list).

## Types and units
- Integers with explicit units in names or newtypes: `current_ma: u32`, `power_w: i32`, `energy_wh: u64`, `voltage_mv: u32`, `duration_s: u32`. Use no floats in control paths. Convert to display units only at the UI or API edge.
- Time is injected: pass `now: Instant`-like monotonic values (u64 ms) into functions. Never read clocks inside domain logic. Use wall-clock time only for schedules and expiries, with explicit timezone handling.
- Commands return `Result<Accepted, Rejected { reason }>` and never panic on external input.

## Errors and robustness
- No `unwrap()` or `expect()` on data from UART, network, NVS or users. `expect` is allowed only for true invariants, with a message.
- Parsers are total: any byte sequence yields `Ok`/`Err`, never a panic. Fuzz them (`cargo fuzz` or proptest on arbitrary bytes).
- Bound all buffers. No unbounded `Vec` growth from external input.

## Tests
- Every OpenSpec scenario maps to a test named after it, e.g. `scenario_user_lowers_limit_during_charge`.
- Use proptest for spec invariants (§16.4): the effective current never exceeds any cap, and stale data never raises current.
- Golden frames from real controllers live in `tests/golden/` and are the reference for the RAPI codec. The emulator is not.

## Dependencies
- Prefer none. Each new crate dependency needs a one-line justification in the PR or task report: `no_std` compatible? Maintained? Size impact on the firmware?
- Allowed by default: `heapless`, `serde` (no_std, derive), `proptest` (dev), `defmt`/`log` facades.

## Style
- `cargo fmt`, `clippy -D warnings`. Small functions, explicit names, no clever generics.
- Comment *why* (protocol quirks with an audit reference), not *what*.
